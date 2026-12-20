using System.Collections.Concurrent;
using GalleryAvalonia.Db;
using GalleryAvalonia.Metadata;
using Microsoft.Data.Sqlite;

namespace GalleryAvalonia.Indexing;

public static class MediaIndexer
{
    public static int IndexCorpus(string corpusDir, string dbPath)
    {
        var absCorpus = Path.GetFullPath(corpusDir);
        if (!Directory.Exists(absCorpus))
            throw new DirectoryNotFoundException($"Corpus directory not found: {absCorpus}");

        var allFiles = Directory.EnumerateFiles(absCorpus, "*", SearchOption.AllDirectories).ToList();
        var bag = new ConcurrentBag<ExtractedMediaInfo>();

        Parallel.ForEach(
            allFiles,
            new ParallelOptions { MaxDegreeOfParallelism = Environment.ProcessorCount },
            file =>
            {
                var info = MediaMetadataReader.InspectFile(file);
                if (info is not null)
                    bag.Add(info);
            });

        var items = bag.ToList();
        var pairedRows = PairAndBuildRows(items);

        using var conn = GalleryDatabase.Open(dbPath);
        GalleryDatabase.EnsureSchema(conn);

        using var tx = conn.BeginTransaction();
        using var cmd = conn.CreateCommand();
        cmd.Transaction = tx;
        cmd.CommandText = """
            INSERT INTO media_items
              (file_path, media_type, captured_at, date_source, file_size, blake3_hash, still_path, video_path, thumb_path, parent_id)
            VALUES
              ($file_path, $media_type, $captured_at, $date_source, $file_size, NULL, $still_path, $video_path, NULL, NULL)
            ON CONFLICT(file_path) DO UPDATE SET
              media_type = excluded.media_type,
              captured_at = excluded.captured_at,
              date_source = excluded.date_source,
              file_size = excluded.file_size,
              still_path = excluded.still_path,
              video_path = excluded.video_path;
            """;

        var pFilePath = cmd.Parameters.Add("$file_path", SqliteType.Text);
        var pMediaType = cmd.Parameters.Add("$media_type", SqliteType.Text);
        var pCapturedAt = cmd.Parameters.Add("$captured_at", SqliteType.Integer);
        var pDateSource = cmd.Parameters.Add("$date_source", SqliteType.Text);
        var pFileSize = cmd.Parameters.Add("$file_size", SqliteType.Integer);
        var pStillPath = cmd.Parameters.Add("$still_path", SqliteType.Text);
        var pVideoPath = cmd.Parameters.Add("$video_path", SqliteType.Text);
        cmd.Prepare();

        foreach (var row in pairedRows)
        {
            pFilePath.Value = row.FilePath;
            pMediaType.Value = row.MediaType;
            pCapturedAt.Value = row.CapturedAt;
            pDateSource.Value = row.DateSource;
            pFileSize.Value = row.FileSize;
            pStillPath.Value = (object?)row.StillPath ?? DBNull.Value;
            pVideoPath.Value = (object?)row.VideoPath ?? DBNull.Value;
            cmd.ExecuteNonQuery();
        }

        tx.Commit();
        return pairedRows.Count;
    }

    private sealed record IndexedRow(
        string FilePath,
        string MediaType,
        long CapturedAt,
        string DateSource,
        long FileSize,
        string? StillPath,
        string? VideoPath);

    private static List<IndexedRow> PairAndBuildRows(List<ExtractedMediaInfo> items)
    {
        var stills = new List<ExtractedMediaInfo>();
        var videos = new List<ExtractedMediaInfo>();

        foreach (var item in items)
        {
            if (item.Kind == MediaKind.Photo)
                stills.Add(item);
            else if (item.Kind == MediaKind.Video)
                videos.Add(item);
        }

        // Deterministic ordering
        stills.Sort((a, b) => StringComparer.OrdinalIgnoreCase.Compare(a.FullPath, b.FullPath));
        videos.Sort((a, b) => StringComparer.OrdinalIgnoreCase.Compare(a.FullPath, b.FullPath));

        var pairedStillPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var pairedVideoPaths = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var rows = new List<IndexedRow>(items.Count);

        // Pass 1: Apple ContentIdentifier pairing (still + .mov)
        var movByCid = new Dictionary<string, Queue<ExtractedMediaInfo>>(StringComparer.OrdinalIgnoreCase);
        foreach (var v in videos)
        {
            if (MediaMetadataReader.IsLivePhotoVideoExtension(v.Extension) && v.ContentIdentifier is not null)
            {
                if (!movByCid.TryGetValue(v.ContentIdentifier, out var q))
                {
                    q = new Queue<ExtractedMediaInfo>();
                    movByCid[v.ContentIdentifier] = q;
                }
                q.Enqueue(v);
            }
        }

        foreach (var s in stills)
        {
            if (!MediaMetadataReader.IsLivePhotoStillExtension(s.Extension) || s.ContentIdentifier is null)
                continue;

            if (movByCid.TryGetValue(s.ContentIdentifier, out var q) && q.Count > 0)
            {
                var v = q.Dequeue();
                pairedStillPaths.Add(s.FullPath);
                pairedVideoPaths.Add(v.FullPath);
                rows.Add(new IndexedRow(
                    FilePath: s.FullPath,
                    MediaType: "live_photo",
                    CapturedAt: s.CapturedAt,
                    DateSource: s.DateSource,
                    FileSize: s.FileSize,
                    StillPath: s.FullPath,
                    VideoPath: v.FullPath));
            }
        }

        // Pass 2: Same-folder identical-stem pairing (.heic/.jpg + .mov)
        var movByFolderStem = new Dictionary<string, Queue<ExtractedMediaInfo>>(StringComparer.OrdinalIgnoreCase);
        foreach (var v in videos)
        {
            if (pairedVideoPaths.Contains(v.FullPath) || !MediaMetadataReader.IsLivePhotoVideoExtension(v.Extension))
                continue;

            var key = $"{v.DirectoryPath}|{v.Stem}";
            if (!movByFolderStem.TryGetValue(key, out var q))
            {
                q = new Queue<ExtractedMediaInfo>();
                movByFolderStem[key] = q;
            }
            q.Enqueue(v);
        }

        foreach (var s in stills)
        {
            if (pairedStillPaths.Contains(s.FullPath) || !MediaMetadataReader.IsLivePhotoStillExtension(s.Extension))
                continue;

            var key = $"{s.DirectoryPath}|{s.Stem}";
            if (movByFolderStem.TryGetValue(key, out var q) && q.Count > 0)
            {
                var v = q.Dequeue();
                pairedStillPaths.Add(s.FullPath);
                pairedVideoPaths.Add(v.FullPath);
                rows.Add(new IndexedRow(
                    FilePath: s.FullPath,
                    MediaType: "live_photo",
                    CapturedAt: s.CapturedAt,
                    DateSource: s.DateSource,
                    FileSize: s.FileSize,
                    StillPath: s.FullPath,
                    VideoPath: v.FullPath));
            }
        }

        // Remaining standalone photos
        foreach (var s in stills)
        {
            if (pairedStillPaths.Contains(s.FullPath))
                continue;
            rows.Add(new IndexedRow(
                FilePath: s.FullPath,
                MediaType: "photo",
                CapturedAt: s.CapturedAt,
                DateSource: s.DateSource,
                FileSize: s.FileSize,
                StillPath: s.FullPath,
                VideoPath: null));
        }

        // Remaining standalone videos (paired .mov files are omitted)
        foreach (var v in videos)
        {
            if (pairedVideoPaths.Contains(v.FullPath))
                continue;
            rows.Add(new IndexedRow(
                FilePath: v.FullPath,
                MediaType: "video",
                CapturedAt: v.CapturedAt,
                DateSource: v.DateSource,
                FileSize: v.FileSize,
                StillPath: null,
                VideoPath: v.FullPath));
        }

        return rows;
    }
}
