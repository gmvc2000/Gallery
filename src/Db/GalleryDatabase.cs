using Microsoft.Data.Sqlite;

namespace GalleryAvalonia.Db;

public sealed record MediaRow(
    long Id,
    string FilePath,
    string MediaType,
    long CapturedAt,
    string DateSource,
    long FileSize,
    string? Blake3Hash,
    string? StillPath,
    string? VideoPath,
    string? ThumbPath,
    long? ParentId);

public static class GalleryDatabase
{
    public static SqliteConnection Open(string dbPath)
    {
        var dir = Path.GetDirectoryName(Path.GetFullPath(dbPath));
        if (!string.IsNullOrEmpty(dir))
            Directory.CreateDirectory(dir);

        var csb = new SqliteConnectionStringBuilder
        {
            DataSource = dbPath,
            Mode = SqliteOpenMode.ReadWriteCreate,
            Cache = SqliteCacheMode.Shared,
            Pooling = false
        };

        var conn = new SqliteConnection(csb.ToString());
        conn.Open();

        using var pragma = conn.CreateCommand();
        pragma.CommandText = """
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA temp_store = MEMORY;
            """;
        pragma.ExecuteNonQuery();
        return conn;
    }

    public static void EnsureSchema(SqliteConnection conn)
    {
        using var cmd = conn.CreateCommand();
        cmd.CommandText = """
            CREATE TABLE IF NOT EXISTS media_items (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              file_path TEXT NOT NULL UNIQUE,
              media_type TEXT NOT NULL,
              captured_at INTEGER NOT NULL,
              date_source TEXT NOT NULL,
              file_size INTEGER NOT NULL,
              blake3_hash TEXT,
              still_path TEXT,
              video_path TEXT,
              thumb_path TEXT,
              parent_id INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_media_captured ON media_items (captured_at DESC, id DESC);
            """;
        cmd.ExecuteNonQuery();
    }

    public static SqliteConnection OpenReadOnly(string dbPath)
    {
        var csb = new SqliteConnectionStringBuilder
        {
            DataSource = dbPath,
            Mode = SqliteOpenMode.ReadOnly,
            Pooling = false
        };
        var conn = new SqliteConnection(csb.ToString());
        conn.Open();
        using var pragma = conn.CreateCommand();
        pragma.CommandText = "PRAGMA busy_timeout = 5000;";
        pragma.ExecuteNonQuery();
        return conn;
    }
}
