using System.Threading.Channels;
using GalleryAvalonia.Db;
using GalleryAvalonia.Metadata;
using Microsoft.Data.Sqlite;

namespace GalleryAvalonia.Watching;

public static class LiveFolderWatcher
{
    private enum WatchOpKind
    {
        Upsert,
        Rename,
        Delete
    }

    private readonly record struct WatchOp(WatchOpKind Kind, string Path, string? OldPath = null);

    public static async Task RunAsync(string watchDir, string dbPath, string readyFilePath, CancellationToken ct)
    {
        var absDir = Path.GetFullPath(watchDir);
        Directory.CreateDirectory(absDir);

        using var conn = GalleryDatabase.Open(dbPath);
        GalleryDatabase.EnsureSchema(conn);

        var channel = Channel.CreateUnbounded<WatchOp>(new UnboundedChannelOptions
        {
            SingleReader = true,
            SingleWriter = false
        });

        using var watcher = new FileSystemWatcher(absDir)
        {
            IncludeSubdirectories = true,
            InternalBufferSize = 65536,
            NotifyFilter = NotifyFilters.FileName | NotifyFilters.LastWrite | NotifyFilters.Size | NotifyFilters.CreationTime
        };

        watcher.Created += (_, e) => channel.Writer.TryWrite(new WatchOp(WatchOpKind.Upsert, Path.GetFullPath(e.FullPath)));
        watcher.Changed += (_, e) => channel.Writer.TryWrite(new WatchOp(WatchOpKind.Upsert, Path.GetFullPath(e.FullPath)));
        watcher.Renamed += (_, e) => channel.Writer.TryWrite(new WatchOp(WatchOpKind.Rename, Path.GetFullPath(e.FullPath), Path.GetFullPath(e.OldFullPath)));
        watcher.Deleted += (_, e) => channel.Writer.TryWrite(new WatchOp(WatchOpKind.Delete, Path.GetFullPath(e.FullPath)));

        var writerTask = Task.Run(() => ProcessEventsAsync(conn, channel.Reader, ct), ct);

        watcher.EnableRaisingEvents = true;

        var readyDir = Path.GetDirectoryName(Path.GetFullPath(readyFilePath));
        if (!string.IsNullOrEmpty(readyDir))
            Directory.CreateDirectory(readyDir);
        await File.WriteAllTextAsync(readyFilePath, "ready", ct);

        try
        {
            await Task.Delay(Timeout.Infinite, ct);
        }
        catch (OperationCanceledException)
        {
            // Clean shutdown
        }
        finally
        {
            watcher.EnableRaisingEvents = false;
            channel.Writer.TryComplete();
            try { await writerTask; } catch { /* ignore shutdown cancel */ }
        }
    }

    private static async Task ProcessEventsAsync(SqliteConnection conn, ChannelReader<WatchOp> reader, CancellationToken ct)
    {
        while (await reader.WaitToReadAsync(ct))
        {
            while (reader.TryRead(out var op))
            {
                try
                {
                    switch (op.Kind)
                    {
                        case WatchOpKind.Upsert:
                            await HandleUpsertAsync(conn, op.Path, ct);
                            break;
                        case WatchOpKind.Rename:
                            await HandleRenameAsync(conn, op.OldPath!, op.Path, ct);
                            break;
                        case WatchOpKind.Delete:
                            HandleDelete(conn, op.Path);
                            break;
                    }
                }
                catch
                {
                    // Keep watcher loop alive even on transient file errors
                }
            }
        }
    }

    private static async Task HandleUpsertAsync(SqliteConnection conn, string fullPath, CancellationToken ct)
    {
        if (MediaMetadataReader.ClassifyExtension(Path.GetExtension(fullPath)) == MediaKind.Unknown)
            return;

        ExtractedMediaInfo? info = null;
        for (int attempt = 0; attempt < 5; attempt++)
        {
            if (!File.Exists(fullPath))
                return;
            try
            {
                info = MediaMetadataReader.InspectFile(fullPath);
                if (info is not null)
                    break;
            }
            catch (IOException)
            {
                await Task.Delay(10, ct);
            }
        }

        if (info is null)
            return;

        string mediaType = info.Kind == MediaKind.Video ? "video" : "photo";
        string? stillPath = info.Kind == MediaKind.Photo ? info.FullPath : null;
        string? videoPath = info.Kind == MediaKind.Video ? info.FullPath : null;

        using var cmd = conn.CreateCommand();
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
        cmd.Parameters.AddWithValue("$file_path", info.FullPath);
        cmd.Parameters.AddWithValue("$media_type", mediaType);
        cmd.Parameters.AddWithValue("$captured_at", info.CapturedAt);
        cmd.Parameters.AddWithValue("$date_source", info.DateSource);
        cmd.Parameters.AddWithValue("$file_size", info.FileSize);
        cmd.Parameters.AddWithValue("$still_path", (object?)stillPath ?? DBNull.Value);
        cmd.Parameters.AddWithValue("$video_path", (object?)videoPath ?? DBNull.Value);
        cmd.ExecuteNonQuery();
    }

    private static async Task HandleRenameAsync(SqliteConnection conn, string oldPath, string newPath, CancellationToken ct)
    {
        using var upd = conn.CreateCommand();
        upd.CommandText = """
            UPDATE media_items
            SET file_path = $new_path,
                still_path = CASE WHEN lower(still_path) = lower($old_path) THEN $new_path ELSE still_path END,
                video_path = CASE WHEN lower(video_path) = lower($old_path) THEN $new_path ELSE video_path END
            WHERE lower(file_path) = lower($old_path);
            """;
        upd.Parameters.AddWithValue("$new_path", newPath);
        upd.Parameters.AddWithValue("$old_path", oldPath);
        int affected = upd.ExecuteNonQuery();

        if (affected == 0)
        {
            HandleDelete(conn, oldPath);
            await HandleUpsertAsync(conn, newPath, ct);
        }
    }

    private static void HandleDelete(SqliteConnection conn, string fullPath)
    {
        using var del = conn.CreateCommand();
        del.CommandText = "DELETE FROM media_items WHERE lower(file_path) = lower($path) OR lower(video_path) = lower($path);";
        del.Parameters.AddWithValue("$path", fullPath);
        del.ExecuteNonQuery();
    }
}
