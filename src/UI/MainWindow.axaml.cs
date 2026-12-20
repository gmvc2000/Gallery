using System.Diagnostics;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.ApplicationLifetimes;
using Avalonia.Media.Imaging;
using Avalonia.Threading;
using Avalonia.VisualTree;
using GalleryAvalonia.Db;

namespace GalleryAvalonia.UI;

public sealed class PhotoTile
{
    private readonly ThumbnailCache _cache;

    public long Id { get; }
    public string FilePath { get; }
    public string MediaType { get; }
    public string? ThumbPath { get; }
    public string DateLabel { get; }
    public bool HasBadge { get; }
    public string BadgeText { get; }

    public Bitmap? Thumbnail => _cache.Get(ThumbPath);

    public PhotoTile(long id, string filePath, string mediaType, long capturedAt, string? thumbPath, ThumbnailCache cache)
    {
        Id = id;
        FilePath = filePath;
        MediaType = mediaType;
        ThumbPath = thumbPath;
        _cache = cache;

        DateLabel = DateTimeOffset.FromUnixTimeSeconds(capturedAt).ToString("yyyy-MM-dd HH:mm");
        if (mediaType == "live_photo")
        {
            HasBadge = true;
            BadgeText = "LIVE";
        }
        else if (mediaType == "video")
        {
            HasBadge = true;
            BadgeText = "VIDEO";
        }
        else
        {
            HasBadge = false;
            BadgeText = string.Empty;
        }
    }
}

public sealed class PhotoRowChunk
{
    public IReadOnlyList<PhotoTile> Tiles { get; }

    public PhotoRowChunk(IReadOnlyList<PhotoTile> tiles)
    {
        Tiles = tiles;
    }
}

public partial class MainWindow : Window
{
    private const int ColumnsPerRow = 5;
    private readonly ThumbnailCache _thumbCache = new(capacity: 128);
    private readonly bool _benchScroll;
    private readonly IClassicDesktopStyleApplicationLifetime? _desktop;
    private int _totalItems;
    private bool _benchStarted;

    public MainWindow() : this(null, false, null)
    {
    }

    public MainWindow(string? dbPath, bool benchScroll, IClassicDesktopStyleApplicationLifetime? desktop)
    {
        _benchScroll = benchScroll;
        _desktop = desktop;

        InitializeComponent();

        if (!string.IsNullOrWhiteSpace(dbPath) && File.Exists(dbPath))
        {
            LoadRowsFromDatabase(dbPath);
        }
        else
        {
            StatusText.Text = "No database specified (--db <path>)";
        }

        Opened += OnWindowOpened;
        Closed += (_, _) => _thumbCache.Dispose();
    }

    private void LoadRowsFromDatabase(string dbPath)
    {
        var tiles = new List<PhotoTile>(10000);
        using var conn = GalleryDatabase.OpenReadOnly(dbPath);
        using var cmd = conn.CreateCommand();
        cmd.CommandText = """
            SELECT id, file_path, media_type, captured_at, thumb_path
            FROM media_items
            ORDER BY captured_at DESC, id DESC;
            """;

        using var reader = cmd.ExecuteReader();
        while (reader.Read())
        {
            long id = reader.GetInt64(0);
            string filePath = reader.GetString(1);
            string mediaType = reader.GetString(2);
            long capturedAt = reader.GetInt64(3);
            string? thumbPath = reader.IsDBNull(4) ? null : reader.GetString(4);
            tiles.Add(new PhotoTile(id, filePath, mediaType, capturedAt, thumbPath, _thumbCache));
        }

        _totalItems = tiles.Count;
        var chunks = new List<PhotoRowChunk>((tiles.Count + ColumnsPerRow - 1) / ColumnsPerRow);
        for (int i = 0; i < tiles.Count; i += ColumnsPerRow)
        {
            int count = Math.Min(ColumnsPerRow, tiles.Count - i);
            var rowTiles = new PhotoTile[count];
            for (int j = 0; j < count; j++)
                rowTiles[j] = tiles[i + j];
            chunks.Add(new PhotoRowChunk(rowTiles));
        }

        TimelineList.ItemsSource = chunks;
        StatusText.Text = $"{_totalItems:N0} items · {chunks.Count:N0} virtualized rows";
    }

    private void OnWindowOpened(object? sender, EventArgs e)
    {
        if (!_benchScroll || _benchStarted)
            return;

        _benchStarted = true;

        // Wait until the initial layout + first Skia render frame completes
        Dispatcher.UIThread.Post(async () =>
        {
            await Task.Delay(120);
            Console.WriteLine("UI_READY");
            Console.Out.Flush();

            // Remain idle for 4 seconds as required by CONTRACT.md
            await Task.Delay(4000);

            RunContinuousVirtualizedScroll();
        }, DispatcherPriority.Loaded);
    }

    private void RunContinuousVirtualizedScroll()
    {
        var scrollViewer = TimelineList.FindDescendantOfType<ScrollViewer>();
        var sw = Stopwatch.StartNew();
        const double durationMs = 5000.0;

        var timer = new DispatcherTimer(DispatcherPriority.Render)
        {
            Interval = TimeSpan.FromMilliseconds(16)
        };
        timer.Tick += (_, _) =>
        {
            double elapsed = sw.Elapsed.TotalMilliseconds;
            double t = Math.Clamp(elapsed / durationMs, 0.0, 1.0);

            if (scrollViewer is not null)
            {
                double maxY = Math.Max(0, scrollViewer.Extent.Height - scrollViewer.Viewport.Height);
                if (maxY > 0)
                {
                    scrollViewer.Offset = new Vector(0, maxY * t);
                }
            }

            if (elapsed >= durationMs)
            {
                timer.Stop();
                Console.WriteLine("UI_SCROLL_DONE");
                Console.Out.Flush();
                if (_desktop is not null)
                    _desktop.Shutdown(0);
                else
                    Close();
            }
        };

        timer.Start();
    }
}
