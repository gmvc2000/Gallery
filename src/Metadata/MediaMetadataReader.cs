using System.Buffers;
using System.Buffers.Binary;
using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using MetadataExtractor;
using MetadataExtractor.Formats.Exif;
using MetadataExtractor.Formats.Exif.Makernotes;
using MetadataExtractor.Formats.Jpeg;
using MetadataExtractor.Formats.QuickTime;

namespace GalleryAvalonia.Metadata;

public enum MediaKind
{
    Unknown,
    Photo,
    Video
}

public sealed record ExtractedMediaInfo(
    string FullPath,
    string DirectoryPath,
    string Stem,
    string Extension,
    MediaKind Kind,
    long CapturedAt,
    string DateSource,
    long FileSize,
    string? ContentIdentifier);

public static partial class MediaMetadataReader
{
    private static readonly HashSet<string> PhotoExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".jpg", ".jpeg", ".png", ".heic", ".heif", ".webp", ".bmp", ".tif", ".tiff", ".gif"
    };

    private static readonly HashSet<string> VideoExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".mov", ".mp4", ".m4v", ".avi", ".mkv", ".webm"
    };

    private static readonly HashSet<string> LiveStillExtensions = new(StringComparer.OrdinalIgnoreCase)
    {
        ".heic", ".heif", ".jpg", ".jpeg"
    };

    [GeneratedRegex(@"(?<!\d)(\d{4})(\d{2})(\d{2})[_-](\d{2})(\d{2})(\d{2})(?!\d)", RegexOptions.Compiled)]
    private static partial Regex FilenameTimestampRegex();

    private static readonly IJpegSegmentMetadataReader[] ExifOnlyReaders = [new ExifReader()];

    private static readonly string[] ExifDateFormats =
    [
        "yyyy:MM:dd HH:mm:ss",
        "yyyy-MM-dd HH:mm:ss",
        "yyyy:MM:dd HH:mm:sszzz",
        "yyyy-MM-ddTHH:mm:ssZ",
        "yyyy-MM-ddTHH:mm:sszzz"
    ];

    public static MediaKind ClassifyExtension(string ext)
    {
        if (PhotoExtensions.Contains(ext)) return MediaKind.Photo;
        if (VideoExtensions.Contains(ext)) return MediaKind.Video;
        return MediaKind.Unknown;
    }

    public static bool IsLivePhotoStillExtension(string ext) => LiveStillExtensions.Contains(ext);

    public static bool IsLivePhotoVideoExtension(string ext) =>
        ext.Equals(".mov", StringComparison.OrdinalIgnoreCase);

    public static ExtractedMediaInfo? InspectFile(string filePath)
    {
        var ext = Path.GetExtension(filePath);
        var kind = ClassifyExtension(ext);
        if (kind == MediaKind.Unknown)
            return null;

        var fullPath = Path.GetFullPath(filePath);
        var fi = new FileInfo(fullPath);
        if (!fi.Exists)
            return null;

        long? capturedAt = null;
        string? dateSource = null;
        string? contentId = null;

        bool isJpg = ext.Equals(".jpg", StringComparison.OrdinalIgnoreCase) ||
                     ext.Equals(".jpeg", StringComparison.OrdinalIgnoreCase);
        bool isHeic = ext.Equals(".heic", StringComparison.OrdinalIgnoreCase) ||
                      ext.Equals(".heif", StringComparison.OrdinalIgnoreCase);
        bool isQtVideo = ext.Equals(".mov", StringComparison.OrdinalIgnoreCase) ||
                         ext.Equals(".mp4", StringComparison.OrdinalIgnoreCase) ||
                         ext.Equals(".m4v", StringComparison.OrdinalIgnoreCase);

        if (isJpg)
        {
            TryReadJpegMetadataFast(fullPath, ref capturedAt, ref dateSource, ref contentId);
        }
        else if (isHeic || isQtVideo)
        {
            TryReadWithMetadataExtractor(fullPath, kind, ref capturedAt, ref dateSource, ref contentId);

            if (isQtVideo && (contentId is null || capturedAt is null))
            {
                var (qtCid, qtCreated) = TryReadQuickTimeIsoBmff(fullPath);
                contentId ??= qtCid;
                if (capturedAt is null && qtCreated is not null)
                {
                    capturedAt = qtCreated;
                    dateSource = "quicktime";
                }
            }
            else if (isHeic && contentId is null)
            {
                contentId = TryReadContentIdFromIsoBmffHeic(fullPath);
            }
        }

        // Waterfall step 2: filename YYYYMMDD_HHMMSS
        if (capturedAt is null)
        {
            if (TryParseFilenameDate(Path.GetFileName(fullPath), out var fnEpoch))
            {
                capturedAt = fnEpoch;
                dateSource = "filename";
            }
        }

        // Waterfall step 3: filesystem mtime
        if (capturedAt is null)
        {
            capturedAt = new DateTimeOffset(fi.LastWriteTimeUtc).ToUnixTimeSeconds();
            dateSource = "mtime";
        }

        if (capturedAt <= 0)
            capturedAt = DateTimeOffset.UtcNow.ToUnixTimeSeconds();

        return new ExtractedMediaInfo(
            FullPath: fullPath,
            DirectoryPath: Path.GetDirectoryName(fullPath) ?? string.Empty,
            Stem: Path.GetFileNameWithoutExtension(fullPath),
            Extension: ext,
            Kind: kind,
            CapturedAt: capturedAt.Value,
            DateSource: dateSource ?? "mtime",
            FileSize: fi.Length,
            ContentIdentifier: string.IsNullOrWhiteSpace(contentId) ? null : contentId.Trim());
    }

    private static void TryReadJpegMetadataFast(
        string fullPath,
        ref long? capturedAt,
        ref string? dateSource,
        ref string? contentId)
    {
        byte[]? rented = null;
        try
        {
            using var fs = new FileStream(fullPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            int readLen = (int)Math.Min(fs.Length, 65536);
            if (readLen < 4) return;

            rented = ArrayPool<byte>.Shared.Rent(readLen);
            int n = fs.Read(rented, 0, readLen);
            if (n < 4 || rented[0] != 0xFF || rented[1] != 0xD8)
                return;

            // Only invoke MetadataExtractor ExifReader if an EXIF APP1 marker is present in the header
            using (var ms = new MemoryStream(rented, 0, n, writable: false))
            {
                var directories = JpegMetadataReader.ReadMetadata(ms, ExifOnlyReaders);
                foreach (var dir in directories)
                {
                    if (capturedAt is null && dir is ExifSubIfdDirectory exifSub)
                    {
                        var raw = exifSub.GetString(ExifDirectoryBase.TagDateTimeOriginal);
                        if (!string.IsNullOrWhiteSpace(raw) && TryParseExifDate(raw, out var epoch))
                        {
                            capturedAt = epoch;
                            dateSource = "exif";
                        }
                    }

                    if (contentId is null && dir is AppleMakernoteDirectory appleMn)
                    {
                        var cid = appleMn.GetString(0x0011);
                        if (!string.IsNullOrWhiteSpace(cid))
                            contentId = cid.Trim('\0', ' ');
                    }
                }
            }

            if (contentId is null)
                contentId = TryReadAppleContentIdFromBuffer(rented.AsSpan(0, n));
        }
        catch
        {
            // Fall through cleanly to filename / mtime waterfall
        }
        finally
        {
            if (rented is not null)
                ArrayPool<byte>.Shared.Return(rented);
        }
    }

    private static string? TryReadAppleContentIdFromBuffer(ReadOnlySpan<byte> buf)
    {
        ReadOnlySpan<byte> appleSig = "Apple iOS\0"u8;
        int idx = buf.IndexOf(appleSig);
        if (idx < 0 || idx + 16 > buf.Length)
            return null;

        var mn = buf.Slice(idx);
        bool bigEndian = mn[12] == (byte)'M' && mn[13] == (byte)'M';
        bool littleEndian = mn[12] == (byte)'I' && mn[13] == (byte)'I';
        if (!bigEndian && !littleEndian)
            return null;

        ushort count = bigEndian
            ? BinaryPrimitives.ReadUInt16BigEndian(mn.Slice(14, 2))
            : BinaryPrimitives.ReadUInt16LittleEndian(mn.Slice(14, 2));

        int pos = 16;
        for (int i = 0; i < count && pos + 12 <= mn.Length; i++, pos += 12)
        {
            ushort tag = bigEndian
                ? BinaryPrimitives.ReadUInt16BigEndian(mn.Slice(pos, 2))
                : BinaryPrimitives.ReadUInt16LittleEndian(mn.Slice(pos, 2));
            if (tag != 0x0011)
                continue;

            uint valCount = bigEndian
                ? BinaryPrimitives.ReadUInt32BigEndian(mn.Slice(pos + 4, 4))
                : BinaryPrimitives.ReadUInt32LittleEndian(mn.Slice(pos + 4, 4));
            uint valOffset = bigEndian
                ? BinaryPrimitives.ReadUInt32BigEndian(mn.Slice(pos + 8, 4))
                : BinaryPrimitives.ReadUInt32LittleEndian(mn.Slice(pos + 8, 4));

            if (valCount > 0 && valCount < 256)
            {
                if (valCount <= 4)
                    return Encoding.ASCII.GetString(mn.Slice(pos + 8, (int)valCount)).Trim('\0', ' ');

                foreach (int baseOff in new[] { (int)valOffset, (int)valOffset + 12 })
                {
                    if (baseOff >= 0 && baseOff + valCount <= mn.Length)
                    {
                        var candidate = Encoding.ASCII.GetString(mn.Slice(baseOff, (int)valCount)).Trim('\0', ' ');
                        if (candidate.Length > 0 && candidate.All(c => c >= 0x20 && c < 0x7F))
                            return candidate;
                    }
                }
            }
        }
        return null;
    }

    private static void TryReadWithMetadataExtractor(
        string fullPath,
        MediaKind kind,
        ref long? capturedAt,
        ref string? dateSource,
        ref string? contentId)
    {
        try
        {
            using var fs = new FileStream(fullPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 16384);
            var directories = ImageMetadataReader.ReadMetadata(fs);

            if (kind == MediaKind.Photo)
            {
                foreach (var dir in directories)
                {
                    if (capturedAt is null && dir is ExifSubIfdDirectory exifSub)
                    {
                        var raw = exifSub.GetString(ExifDirectoryBase.TagDateTimeOriginal);
                        if (!string.IsNullOrWhiteSpace(raw) && TryParseExifDate(raw, out var epoch))
                        {
                            capturedAt = epoch;
                            dateSource = "exif";
                        }
                    }

                    if (contentId is null && dir is AppleMakernoteDirectory appleMn)
                    {
                        var cid = appleMn.GetString(0x0011);
                        if (!string.IsNullOrWhiteSpace(cid))
                            contentId = cid.Trim('\0', ' ');
                    }
                }
            }
            else if (kind == MediaKind.Video)
            {
                foreach (var dir in directories)
                {
                    if (capturedAt is null && dir is QuickTimeMovieHeaderDirectory movHdr)
                    {
                        if (movHdr.TryGetDateTime(QuickTimeMovieHeaderDirectory.TagCreated, out var dt) && dt.Year >= 1971)
                        {
                            var utc = dt.Kind == DateTimeKind.Utc ? dt : DateTime.SpecifyKind(dt, DateTimeKind.Utc);
                            capturedAt = new DateTimeOffset(utc).ToUnixTimeSeconds();
                            dateSource = "quicktime";
                        }
                    }

                    if (contentId is null && dir is QuickTimeMetadataHeaderDirectory qtMeta)
                    {
                        foreach (var tag in qtMeta.Tags)
                        {
                            if (tag.Name.Contains("Content Identifier", StringComparison.OrdinalIgnoreCase) ||
                                tag.Name.Equals("com.apple.quicktime.content.identifier", StringComparison.OrdinalIgnoreCase))
                            {
                                var val = qtMeta.GetString(tag.Type);
                                if (!string.IsNullOrWhiteSpace(val))
                                {
                                    contentId = val.Trim('\0', ' ');
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        catch
        {
            // Fall through cleanly to binary fallback / filename / mtime waterfall
        }
    }

    private static bool TryParseExifDate(string raw, out long unixSeconds)
    {
        var trimmed = raw.Trim('\0', ' ');
        if (DateTimeOffset.TryParseExact(
                trimmed,
                ExifDateFormats,
                CultureInfo.InvariantCulture,
                DateTimeStyles.AssumeUniversal | DateTimeStyles.AdjustToUniversal,
                out var dto))
        {
            unixSeconds = dto.ToUnixTimeSeconds();
            return unixSeconds > 0;
        }

        unixSeconds = 0;
        return false;
    }

    private static bool TryParseFilenameDate(string fileName, out long unixSeconds)
    {
        var m = FilenameTimestampRegex().Match(fileName);
        if (m.Success &&
            int.TryParse(m.Groups[1].Value, out int y) &&
            int.TryParse(m.Groups[2].Value, out int mo) &&
            int.TryParse(m.Groups[3].Value, out int d) &&
            int.TryParse(m.Groups[4].Value, out int h) &&
            int.TryParse(m.Groups[5].Value, out int mi) &&
            int.TryParse(m.Groups[6].Value, out int s) &&
            y is >= 1970 and <= 2100 && mo is >= 1 and <= 12 && d is >= 1 and <= 31 &&
            h is >= 0 and <= 23 && mi is >= 0 and <= 59 && s is >= 0 and <= 59)
        {
            try
            {
                var dt = new DateTimeOffset(y, mo, d, h, mi, s, TimeSpan.Zero);
                unixSeconds = dt.ToUnixTimeSeconds();
                return true;
            }
            catch
            {
                // Invalid calendar date (e.g. Feb 30)
            }
        }

        unixSeconds = 0;
        return false;
    }

    /// <summary>
    /// Fast lightweight ISOBMFF / QuickTime box walker extracting com.apple.quicktime.content.identifier
    /// (from moov/meta/keys + ilst) and creation_time (from moov/mvhd or meta).
    /// </summary>
    private static (string? ContentId, long? CreatedAt) TryReadQuickTimeIsoBmff(string path)
    {
        try
        {
            using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            long len = fs.Length;
            string? contentId = null;
            long? createdAt = null;
            WalkIsoBoxes(fs, 0, len, ref contentId, ref createdAt, depth: 0);
            return (contentId, createdAt);
        }
        catch
        {
            return (null, null);
        }
    }

    private static string? TryReadContentIdFromIsoBmffHeic(string path)
    {
        byte[]? rented = null;
        try
        {
            using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            int readLen = (int)Math.Min(fs.Length, 131072);
            rented = ArrayPool<byte>.Shared.Rent(readLen);
            int n = fs.Read(rented, 0, readLen);
            return TryReadAppleContentIdFromBuffer(rented.AsSpan(0, n));
        }
        catch
        {
            return null;
        }
        finally
        {
            if (rented is not null)
                ArrayPool<byte>.Shared.Return(rented);
        }
    }

    private static void WalkIsoBoxes(
        FileStream fs,
        long start,
        long end,
        ref string? contentId,
        ref long? createdAt,
        int depth)
    {
        if (depth > 6) return;

        Span<byte> hdr = stackalloc byte[8];
        Span<byte> ext = stackalloc byte[8];
        long pos = start;

        while (pos + 8 <= end)
        {
            fs.Position = pos;
            if (fs.Read(hdr) < 8) break;

            ulong size = BinaryPrimitives.ReadUInt32BigEndian(hdr[..4]);
            string type = Encoding.ASCII.GetString(hdr[4..8]);
            long headerLen = 8;

            if (size == 1)
            {
                if (pos + 16 > end || fs.Read(ext) < 8) break;
                size = BinaryPrimitives.ReadUInt64BigEndian(ext);
                headerLen = 16;
            }
            else if (size == 0)
            {
                size = (ulong)(end - pos);
            }

            if (size < (ulong)headerLen || pos + (long)size > end)
                break;

            long payloadStart = pos + headerLen;
            long boxEnd = pos + (long)size;

            if (type is "moov" or "udta")
            {
                WalkIsoBoxes(fs, payloadStart, boxEnd, ref contentId, ref createdAt, depth + 1);
            }
            else if (type == "mvhd" && createdAt is null)
            {
                var mvhdLen = (int)Math.Min(boxEnd - payloadStart, 32);
                if (mvhdLen >= 16)
                {
                    var buf = new byte[mvhdLen];
                    fs.Position = payloadStart;
                    if (fs.Read(buf, 0, mvhdLen) == mvhdLen)
                    {
                        byte version = buf[0];
                        ulong macSeconds = version == 1 && mvhdLen >= 20
                            ? BinaryPrimitives.ReadUInt64BigEndian(buf.AsSpan(4, 8))
                            : BinaryPrimitives.ReadUInt32BigEndian(buf.AsSpan(4, 4));
                        // QuickTime epoch is 1904-01-01; Unix epoch offset is 2082844800 seconds
                        if (macSeconds > 2082844800UL)
                            createdAt = (long)(macSeconds - 2082844800UL);
                    }
                }
            }
            else if (type == "meta")
            {
                ParseQuickTimeMetaBox(fs, payloadStart, boxEnd, ref contentId, ref createdAt);
            }

            pos = boxEnd;
        }
    }

    private static void ParseQuickTimeMetaBox(
        FileStream fs,
        long payloadStart,
        long boxEnd,
        ref string? contentId,
        ref long? createdAt)
    {
        long total = boxEnd - payloadStart;
        if (total <= 8 || total > 1024 * 1024) return;

        var data = new byte[total];
        fs.Position = payloadStart;
        if (fs.Read(data, 0, data.Length) != data.Length) return;

        // QuickTime 'meta' may be either a FullBox (4-byte version/flags = 0x00000000) or direct child boxes
        int offset = 0;
        if (data.Length >= 12 &&
            data[0] == 0 && data[1] == 0 && data[2] == 0 && data[3] == 0 &&
            (IsAsciiFourCC(data.AsSpan(8, 4))))
        {
            offset = 4;
        }

        var keyNames = new List<string>();
        int ilstStart = -1;
        int ilstEnd = -1;

        int pos = offset;
        while (pos + 8 <= data.Length)
        {
            int sz = (int)BinaryPrimitives.ReadUInt32BigEndian(data.AsSpan(pos, 4));
            if (sz < 8 || pos + sz > data.Length) break;
            string childType = Encoding.ASCII.GetString(data, pos + 4, 4);

            if (childType == "keys" && sz >= 16)
            {
                uint entryCount = BinaryPrimitives.ReadUInt32BigEndian(data.AsSpan(pos + 12, 4));
                int kpos = pos + 16;
                for (uint i = 0; i < entryCount && kpos + 8 <= pos + sz; i++)
                {
                    int ksz = (int)BinaryPrimitives.ReadUInt32BigEndian(data.AsSpan(kpos, 4));
                    if (ksz < 8 || kpos + ksz > pos + sz) break;
                    string keyStr = Encoding.UTF8.GetString(data, kpos + 8, ksz - 8);
                    keyNames.Add(keyStr);
                    kpos += ksz;
                }
            }
            else if (childType == "ilst")
            {
                ilstStart = pos + 8;
                ilstEnd = pos + sz;
            }

            pos += sz;
        }

        if (ilstStart >= 0 && keyNames.Count > 0)
        {
            int ipos = ilstStart;
            while (ipos + 8 <= ilstEnd)
            {
                int isz = (int)BinaryPrimitives.ReadUInt32BigEndian(data.AsSpan(ipos, 4));
                if (isz < 8 || ipos + isz > ilstEnd) break;
                int keyIndex = (int)BinaryPrimitives.ReadUInt32BigEndian(data.AsSpan(ipos + 4, 4));
                if (keyIndex >= 1 && keyIndex <= keyNames.Count)
                {
                    string keyName = keyNames[keyIndex - 1];
                    string? val = ExtractIlstDataValue(data.AsSpan(ipos + 8, isz - 8));
                    if (!string.IsNullOrWhiteSpace(val))
                    {
                        if (contentId is null &&
                            keyName.Equals("com.apple.quicktime.content.identifier", StringComparison.OrdinalIgnoreCase))
                        {
                            contentId = val.Trim('\0', ' ');
                        }
                        else if (createdAt is null &&
                                 (keyName.Equals("com.apple.quicktime.creationdate", StringComparison.OrdinalIgnoreCase) ||
                                  keyName.Equals("creation_time", StringComparison.OrdinalIgnoreCase)))
                        {
                            if (DateTimeOffset.TryParse(val, CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal, out var dto))
                                createdAt = dto.ToUnixTimeSeconds();
                        }
                    }
                }
                ipos += isz;
            }
        }
    }

    private static string? ExtractIlstDataValue(ReadOnlySpan<byte> itemPayload)
    {
        int pos = 0;
        while (pos + 8 <= itemPayload.Length)
        {
            int sz = (int)BinaryPrimitives.ReadUInt32BigEndian(itemPayload.Slice(pos, 4));
            if (sz < 8 || pos + sz > itemPayload.Length) break;
            if (itemPayload[pos + 4] == (byte)'d' &&
                itemPayload[pos + 5] == (byte)'a' &&
                itemPayload[pos + 6] == (byte)'t' &&
                itemPayload[pos + 7] == (byte)'a' &&
                sz > 16)
            {
                return Encoding.UTF8.GetString(itemPayload.Slice(pos + 16, sz - 16));
            }
            pos += sz;
        }
        return null;
    }

    private static bool IsAsciiFourCC(ReadOnlySpan<byte> s) =>
        s.Length == 4 &&
        s[0] is >= 0x20 and <= 0x7E &&
        s[1] is >= 0x20 and <= 0x7E &&
        s[2] is >= 0x20 and <= 0x7E &&
        s[3] is >= 0x20 and <= 0x7E;
}
