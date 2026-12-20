using System.Collections.Concurrent;
using System.Text.Json;
using Blake3;
using GalleryAvalonia.Db;
using Microsoft.Data.Sqlite;

namespace GalleryAvalonia.Deduplication;

public static class Blake3Deduplicator
{
    private const int PartialChunkBytes = 65536; // 64 KiB head + 64 KiB tail

    public static List<List<string>> RunDedup(string corpusDir, string dbPath, string outJsonPath)
    {
        var absCorpus = Path.GetFullPath(corpusDir);
        if (!Directory.Exists(absCorpus))
            throw new DirectoryNotFoundException($"Corpus directory not found: {absCorpus}");

        // Stage 1: Group by exact file size
        var bySize = new Dictionary<long, List<string>>();
        foreach (var file in Directory.EnumerateFiles(absCorpus, "*", SearchOption.AllDirectories))
        {
            var full = Path.GetFullPath(file);
            long len = new FileInfo(full).Length;
            if (!bySize.TryGetValue(len, out var list))
            {
                list = [];
                bySize[len] = list;
            }
            list.Add(full);
        }

        var sizeCandidates = bySize
            .Where(kv => kv.Value.Count > 1)
            .SelectMany(kv => kv.Value.Select(p => (Path: p, Size: kv.Key)))
            .ToList();

        // Stage 2: Partial BLAKE3 (first 64 KiB + last 64 KiB)
        var partialResults = new ConcurrentBag<(string Path, long Size, string PartialHash)>();
        Parallel.ForEach(sizeCandidates, item =>
        {
            var ph = ComputePartialBlake3(item.Path, item.Size);
            partialResults.Add((item.Path, item.Size, ph));
        });

        var fullCandidates = partialResults
            .GroupBy(x => (x.Size, x.PartialHash))
            .Where(g => g.Count() > 1)
            .SelectMany(g => g.Select(x => x.Path))
            .ToList();

        // Stage 3: Full streaming BLAKE3
        var fullHashes = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        Parallel.ForEach(fullCandidates, path =>
        {
            fullHashes[path] = ComputeFullBlake3(path);
        });

        // Persist blake3_hash to SQLite WAL database
        using (var conn = GalleryDatabase.Open(dbPath))
        {
            GalleryDatabase.EnsureSchema(conn);
            using var tx = conn.BeginTransaction();
            using var cmd = conn.CreateCommand();
            cmd.Transaction = tx;
            cmd.CommandText = "UPDATE media_items SET blake3_hash = $hash WHERE lower(file_path) = lower($path);";
            var pHash = cmd.Parameters.Add("$hash", SqliteType.Text);
            var pPath = cmd.Parameters.Add("$path", SqliteType.Text);
            cmd.Prepare();

            foreach (var kv in fullHashes)
            {
                pHash.Value = kv.Value;
                pPath.Value = kv.Key;
                cmd.ExecuteNonQuery();
            }
            tx.Commit();
        }

        // Build sorted duplicate groups (forward-slash paths relative to corpusDir)
        var groups = fullHashes
            .GroupBy(kv => kv.Value, StringComparer.OrdinalIgnoreCase)
            .Where(g => g.Count() > 1)
            .Select(g => g
                .Select(kv => Path.GetRelativePath(absCorpus, kv.Key).Replace('\\', '/'))
                .OrderBy(p => p, StringComparer.OrdinalIgnoreCase)
                .ToList())
            .OrderBy(g => g[0], StringComparer.OrdinalIgnoreCase)
            .ToList();

        var outDir = Path.GetDirectoryName(Path.GetFullPath(outJsonPath));
        if (!string.IsNullOrEmpty(outDir))
            Directory.CreateDirectory(outDir);

        var json = JsonSerializer.Serialize(groups, new JsonSerializerOptions { WriteIndented = true });
        File.WriteAllText(outJsonPath, json);
        return groups;
    }

    private static string ComputePartialBlake3(string path, long size)
    {
        using var hasher = Hasher.New();
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 65536);

        if (size <= PartialChunkBytes * 2L)
        {
            Span<byte> buf = stackalloc byte[32768];
            int read;
            while ((read = fs.Read(buf)) > 0)
                hasher.Update(buf[..read]);
        }
        else
        {
            var buf = new byte[PartialChunkBytes];
            int headRead = ReadExact(fs, buf, PartialChunkBytes);
            hasher.Update(buf.AsSpan(0, headRead));

            fs.Seek(-PartialChunkBytes, SeekOrigin.End);
            int tailRead = ReadExact(fs, buf, PartialChunkBytes);
            hasher.Update(buf.AsSpan(0, tailRead));
        }

        return hasher.Finalize().ToString();
    }

    private static string ComputeFullBlake3(string path)
    {
        using var hasher = Hasher.New();
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 131072);
        var buf = new byte[131072];
        int read;
        while ((read = fs.Read(buf, 0, buf.Length)) > 0)
            hasher.Update(buf.AsSpan(0, read));
        return hasher.Finalize().ToString();
    }

    private static int ReadExact(Stream s, byte[] buffer, int count)
    {
        int total = 0;
        while (total < count)
        {
            int n = s.Read(buffer, total, count - total);
            if (n == 0) break;
            total += n;
        }
        return total;
    }
}
