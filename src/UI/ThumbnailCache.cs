using Avalonia.Media.Imaging;

namespace GalleryAvalonia.UI;

/// <summary>
/// Bounded LRU cache of Skia-decoded thumbnails (supports WebP, JPEG, PNG natively via Avalonia.Skia).
/// Prevents redundant decodes and caps memory footprint during rapid scrolling across 10k+ items.
/// </summary>
public sealed class ThumbnailCache : IDisposable
{
    private readonly int _capacity;
    private readonly object _lock = new();
    private readonly Dictionary<string, LinkedListNode<(string Key, Bitmap Value)>> _map;
    private readonly LinkedList<(string Key, Bitmap Value)> _lru = new();
    private bool _disposed;

    public ThumbnailCache(int capacity = 128)
    {
        _capacity = capacity;
        _map = new Dictionary<string, LinkedListNode<(string, Bitmap)>>(capacity, StringComparer.OrdinalIgnoreCase);
    }

    public Bitmap? Get(string? path)
    {
        if (string.IsNullOrWhiteSpace(path))
            return null;

        lock (_lock)
        {
            if (_disposed)
                return null;

            if (_map.TryGetValue(path, out var existing))
            {
                _lru.Remove(existing);
                _lru.AddFirst(existing);
                return existing.Value.Value;
            }
        }

        if (!File.Exists(path))
            return null;

        Bitmap? decoded;
        try
        {
            using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            decoded = Bitmap.DecodeToWidth(fs, 240);
        }
        catch
        {
            return null;
        }

        lock (_lock)
        {
            if (_disposed)
            {
                decoded.Dispose();
                return null;
            }

            if (_map.TryGetValue(path, out var already))
            {
                decoded.Dispose();
                return already.Value.Value;
            }

            var node = new LinkedListNode<(string, Bitmap)>((path, decoded));
            _lru.AddFirst(node);
            _map[path] = node;

            while (_map.Count > _capacity && _lru.Last is { } oldest)
            {
                _lru.RemoveLast();
                _map.Remove(oldest.Value.Key);
                oldest.Value.Value.Dispose();
            }

            return decoded;
        }
    }

    public void Dispose()
    {
        lock (_lock)
        {
            if (_disposed) return;
            _disposed = true;
            foreach (var entry in _lru)
                entry.Value.Dispose();
            _lru.Clear();
            _map.Clear();
        }
    }
}
