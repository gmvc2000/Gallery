using GalleryAvalonia.Db;
using GalleryAvalonia.Metadata;
using ImageMagick;

namespace GalleryAvalonia.Editing;

public static class SiblingEditor
{
    public static string CreateAiEditSibling(string originalPath, string dbPath)
    {
        var absOriginal = Path.GetFullPath(originalPath);
        if (!File.Exists(absOriginal))
            throw new FileNotFoundException($"Original image not found: {absOriginal}", absOriginal);

        var dir = Path.GetDirectoryName(absOriginal) ?? throw new InvalidOperationException("Cannot determine parent folder.");
        var stem = Path.GetFileNameWithoutExtension(absOriginal);
        var siblingPath = Path.Combine(dir, $"{stem}_ai_edit.png");

        // Non-destructive edit: decode original read-only, apply AutoLevel, write sibling PNG
        using (var img = new MagickImage(absOriginal))
        {
            img.AutoLevel();
            img.Write(siblingPath, MagickFormat.Png);
        }

        var origInfo = MediaMetadataReader.InspectFile(absOriginal)
            ?? throw new InvalidOperationException($"Unsupported media file: {absOriginal}");
        var sibInfo = MediaMetadataReader.InspectFile(siblingPath)
            ?? throw new InvalidOperationException($"Failed to inspect created sibling: {siblingPath}");

        using var conn = GalleryDatabase.Open(dbPath);
        GalleryDatabase.EnsureSchema(conn);
        using var tx = conn.BeginTransaction();

        long origId;
        using (var findCmd = conn.CreateCommand())
        {
            findCmd.Transaction = tx;
            findCmd.CommandText = "SELECT id FROM media_items WHERE lower(file_path) = lower($path) LIMIT 1;";
            findCmd.Parameters.AddWithValue("$path", absOriginal);
            var scalar = findCmd.ExecuteScalar();
            if (scalar is long existingId)
            {
                origId = existingId;
            }
            else
            {
                using var insOrig = conn.CreateCommand();
                insOrig.Transaction = tx;
                insOrig.CommandText = """
                    INSERT INTO media_items
                      (file_path, media_type, captured_at, date_source, file_size, blake3_hash, still_path, video_path, thumb_path, parent_id)
                    VALUES
                      ($file_path, 'photo', $captured_at, $date_source, $file_size, NULL, $file_path, NULL, NULL, NULL);
                    SELECT last_insert_rowid();
                    """;
                insOrig.Parameters.AddWithValue("$file_path", origInfo.FullPath);
                insOrig.Parameters.AddWithValue("$captured_at", origInfo.CapturedAt);
                insOrig.Parameters.AddWithValue("$date_source", origInfo.DateSource);
                insOrig.Parameters.AddWithValue("$file_size", origInfo.FileSize);
                origId = (long)(insOrig.ExecuteScalar() ?? throw new InvalidOperationException("Failed to insert original row."));
            }
        }

        using (var insSib = conn.CreateCommand())
        {
            insSib.Transaction = tx;
            insSib.CommandText = """
                INSERT INTO media_items
                  (file_path, media_type, captured_at, date_source, file_size, blake3_hash, still_path, video_path, thumb_path, parent_id)
                VALUES
                  ($file_path, 'photo', $captured_at, $date_source, $file_size, NULL, $file_path, NULL, NULL, $parent_id)
                ON CONFLICT(file_path) DO UPDATE SET
                  captured_at = excluded.captured_at,
                  date_source = excluded.date_source,
                  file_size = excluded.file_size,
                  parent_id = excluded.parent_id;
                """;
            insSib.Parameters.AddWithValue("$file_path", sibInfo.FullPath);
            insSib.Parameters.AddWithValue("$captured_at", origInfo.CapturedAt);
            insSib.Parameters.AddWithValue("$date_source", origInfo.DateSource);
            insSib.Parameters.AddWithValue("$file_size", sibInfo.FileSize);
            insSib.Parameters.AddWithValue("$parent_id", origId);
            insSib.ExecuteNonQuery();
        }

        tx.Commit();
        return siblingPath;
    }
}
