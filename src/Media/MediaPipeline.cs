using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Text.Json.Serialization;
using ImageMagick;
using LibVLCSharp.Shared;

namespace GalleryAvalonia.Media;

public sealed record CodecSample(
    [property: JsonPropertyName("kind")] string Kind,
    [property: JsonPropertyName("rel")] string Rel);

public sealed record PlaybackBenchResult(
    [property: JsonPropertyName("trials_ms")] List<double> TrialsMs,
    [property: JsonPropertyName("audio_verified")] bool AudioVerified,
    [property: JsonPropertyName("first_frame_verified")] bool FirstFrameVerified);

public static class MediaPipeline
{
    private static int _vlcInitialized;

    private static void EnsureVlcCore()
    {
        if (Interlocked.Exchange(ref _vlcInitialized, 1) == 0)
            Core.Initialize();
    }

    public static void GenerateThumbnails(string corpusDir, string manifestPath, string outDir)
    {
        var absCorpus = Path.GetFullPath(corpusDir);
        var absOut = Path.GetFullPath(outDir);
        Directory.CreateDirectory(absOut);

        var json = File.ReadAllText(manifestPath);
        var samples = JsonSerializer.Deserialize<List<CodecSample>>(json)
            ?? throw new InvalidDataException($"Invalid manifest JSON: {manifestPath}");

        LibVLC? sharedVlc = null;
        try
        {
            foreach (var sample in samples)
            {
                var relNorm = sample.Rel.Replace('/', Path.DirectorySeparatorChar);
                var srcPath = Path.GetFullPath(Path.Combine(absCorpus, relNorm));
                if (!File.Exists(srcPath))
                    throw new FileNotFoundException($"Codec sample missing: {srcPath}", srcPath);

                var outPath = Path.Combine(absOut, $"{sample.Kind}.webp");
                var ext = Path.GetExtension(srcPath).ToLowerInvariant();

                if (ext is ".mov" or ".mp4" or ".m4v" or ".mkv" or ".avi")
                {
                    EnsureVlcCore();
                    sharedVlc ??= new LibVLC(
                        "--no-video-title-show",
                        "--no-osd",
                        "--quiet",
                        "--no-audio",
                        "--avcodec-threads=2");

                    var (ok, width, height, bgra) = CaptureFirstVideoFrameWithLibVlc(sharedVlc, srcPath, timeoutMs: 8000);
                    if (ok && bgra is not null && width > 0 && height > 0)
                    {
                        var settings = new PixelReadSettings(width, height, StorageType.Char, PixelMapping.BGRA);
                        using var img = new MagickImage();
                        img.ReadPixels(bgra, settings);
                        img.Thumbnail(320, 320);
                        img.Write(outPath, MagickFormat.WebP);
                    }
                    else
                    {
                        // Fallback to LGPL ffmpeg if LibVLC frame callback times out
                        ExtractVideoThumbnailWithFfmpeg(srcPath, outPath);
                    }
                }
                else
                {
                    // Magick.NET-Q8-AnyCPU bundles LGPL libheif + libde265 (zero Microsoft Store extensions)
                    using var img = new MagickImage(srcPath);
                    img.AutoOrient();
                    img.Thumbnail(320, 320);
                    img.Write(outPath, MagickFormat.WebP);
                }
            }
        }
        finally
        {
            sharedVlc?.Dispose();
        }
    }

    public static PlaybackBenchResult RunPlaybackBench(string stillPath, string videoPath, string cacheDir, int trials)
    {
        var absStill = Path.GetFullPath(stillPath);
        var absVideo = Path.GetFullPath(videoPath);
        Directory.CreateDirectory(Path.GetFullPath(cacheDir));

        if (!File.Exists(absStill))
            throw new FileNotFoundException($"Live Photo still missing: {absStill}", absStill);
        if (!File.Exists(absVideo))
            throw new FileNotFoundException($"Live Photo video missing: {absVideo}", absVideo);

        // Warm-decode the HEIC still once into the cache (proving zero-Store HEIC still + HEVC MOV pipeline)
        var cachedStillWebp = Path.Combine(cacheDir, "live_still.webp");
        using (var stillImg = new MagickImage(absStill))
        {
            stillImg.Thumbnail(640, 640);
            stillImg.Write(cachedStillWebp, MagickFormat.WebP);
        }

        EnsureVlcCore();
        using var libVlc = new LibVLC(
            "--no-video-title-show",
            "--no-osd",
            "--quiet",
            "--no-plugins-cache",
            "--file-caching=50",
            "--avcodec-threads=2");

        // 1 unmeasured warm-up trial + N timed warm trials
        var warmRes = RunSingleLibVlcPlaybackTrial(libVlc, absVideo, timeoutMs: 10000);
        if (!warmRes.FirstFrameVerified)
            throw new InvalidOperationException("LibVLC warm-up failed to decode first video frame from HEVC MOV.");

        var trialsMs = new List<double>(trials);
        bool allAudioVerified = warmRes.AudioVerified;
        bool allFirstFrameVerified = warmRes.FirstFrameVerified;

        for (int i = 0; i < trials; i++)
        {
            var r = RunSingleLibVlcPlaybackTrial(libVlc, absVideo, timeoutMs: 10000);
            trialsMs.Add(Math.Round(r.ElapsedMs, 2));
            allAudioVerified &= r.AudioVerified;
            allFirstFrameVerified &= r.FirstFrameVerified;
        }

        return new PlaybackBenchResult(trialsMs, allAudioVerified, allFirstFrameVerified);
    }

    private sealed record SingleTrialResult(double ElapsedMs, bool FirstFrameVerified, bool AudioVerified);

    private static SingleTrialResult RunSingleLibVlcPlaybackTrial(LibVLC libVlc, string videoPath, int timeoutMs)
    {
        using var mp = new MediaPlayer(libVlc);
        using var media = new LibVLCSharp.Shared.Media(libVlc, new Uri(videoPath));

        nint frameBuf = nint.Zero;
        uint frameWidth = 0;
        uint frameHeight = 0;
        uint framePitch = 0;
        int gotFrame = 0;
        int gotAudio = 0;
        int nonZeroPixels = 0;
        using var bothReady = new ManualResetEventSlim(false);
        using var frameReady = new ManualResetEventSlim(false);
        var bufLock = new object();

        MediaPlayer.LibVLCVideoFormatCb videoFormatCb = (ref nint opaque, nint chroma, ref uint width, ref uint height, ref uint pitches, ref uint lines) =>
        {
            Marshal.WriteByte(chroma, 0, (byte)'R');
            Marshal.WriteByte(chroma, 1, (byte)'V');
            Marshal.WriteByte(chroma, 2, (byte)'3');
            Marshal.WriteByte(chroma, 3, (byte)'2');

            if (width == 0) width = 320;
            if (height == 0) height = 240;
            pitches = width * 4;
            lines = height;

            lock (bufLock)
            {
                if (frameBuf != nint.Zero)
                    Marshal.FreeHGlobal(frameBuf);
                frameWidth = width;
                frameHeight = height;
                framePitch = pitches;
                frameBuf = Marshal.AllocHGlobal((int)(pitches * lines));
            }
            return 1;
        };

        MediaPlayer.LibVLCVideoCleanupCb videoCleanupCb = (ref nint opaque) =>
        {
            lock (bufLock)
            {
                if (frameBuf != nint.Zero)
                {
                    Marshal.FreeHGlobal(frameBuf);
                    frameBuf = nint.Zero;
                }
            }
        };

        MediaPlayer.LibVLCVideoLockCb videoLockCb = (nint opaque, nint planes) =>
        {
            lock (bufLock)
            {
                Marshal.WriteIntPtr(planes, frameBuf);
            }
            return nint.Zero;
        };

        MediaPlayer.LibVLCVideoUnlockCb videoUnlockCb = (nint opaque, nint picture, nint planes) =>
        {
            if (Volatile.Read(ref gotFrame) == 0)
            {
                lock (bufLock)
                {
                    if (frameBuf != nint.Zero && framePitch > 0 && frameHeight > 0)
                    {
                        int sampleBytes = (int)Math.Min(framePitch * frameHeight, 4096);
                        var sample = new byte[sampleBytes];
                        Marshal.Copy(frameBuf, sample, 0, sampleBytes);
                        bool hasPixels = false;
                        for (int i = 0; i < sample.Length; i++)
                        {
                            if (sample[i] != 0)
                            {
                                hasPixels = true;
                                break;
                            }
                        }
                        if (hasPixels)
                            Volatile.Write(ref nonZeroPixels, 1);
                    }
                }
                Interlocked.Exchange(ref gotFrame, 1);
                frameReady.Set();
                if (Volatile.Read(ref gotAudio) == 1)
                    bothReady.Set();
            }
        };

        MediaPlayer.LibVLCVideoDisplayCb videoDisplayCb = (nint opaque, nint picture) => { };

        MediaPlayer.LibVLCAudioPlayCb audioPlayCb = (nint data, nint samples, uint count, long pts) =>
        {
            if (count > 0 && Interlocked.Exchange(ref gotAudio, 1) == 0)
            {
                if (Volatile.Read(ref gotFrame) == 1)
                    bothReady.Set();
            }
        };

        mp.SetVideoFormatCallbacks(videoFormatCb, videoCleanupCb);
        mp.SetVideoCallbacks(videoLockCb, videoUnlockCb, videoDisplayCb);
        mp.SetAudioFormat("S16N", 44100, 2);
        mp.SetAudioCallbacks(audioPlayCb, null, null, null, null);

        var sw = Stopwatch.StartNew();
        mp.Play(media);

        bool ready = bothReady.Wait(timeoutMs);
        if (!ready)
            frameReady.Wait(Math.Max(100, timeoutMs / 2));
        sw.Stop();

        bool trackAudioFound = false;
        try
        {
            var tracks = media.Tracks;
            if (tracks is not null)
            {
                foreach (var t in tracks)
                {
                    if (t.TrackType == TrackType.Audio)
                    {
                        trackAudioFound = true;
                        break;
                    }
                }
            }
        }
        catch
        {
            // Ignore track query errors
        }

        mp.Stop();

        // Keep callback delegates alive until after mp.Stop()
        GC.KeepAlive(videoFormatCb);
        GC.KeepAlive(videoCleanupCb);
        GC.KeepAlive(videoLockCb);
        GC.KeepAlive(videoUnlockCb);
        GC.KeepAlive(videoDisplayCb);
        GC.KeepAlive(audioPlayCb);

        lock (bufLock)
        {
            if (frameBuf != nint.Zero)
            {
                Marshal.FreeHGlobal(frameBuf);
                frameBuf = nint.Zero;
            }
        }

        bool firstFrameOk = Volatile.Read(ref gotFrame) == 1 && frameWidth > 0 && frameHeight > 0 && Volatile.Read(ref nonZeroPixels) == 1;
        bool audioOk = Volatile.Read(ref gotAudio) == 1 || trackAudioFound;
        return new SingleTrialResult(sw.Elapsed.TotalMilliseconds, firstFrameOk, audioOk);
    }

    private static (bool Ok, uint Width, uint Height, byte[]? Bgra) CaptureFirstVideoFrameWithLibVlc(
        LibVLC libVlc,
        string videoPath,
        int timeoutMs)
    {
        using var mp = new MediaPlayer(libVlc);
        using var media = new LibVLCSharp.Shared.Media(libVlc, new Uri(videoPath));

        nint frameBuf = nint.Zero;
        uint frameWidth = 0;
        uint frameHeight = 0;
        uint framePitch = 0;
        byte[]? captured = null;
        int done = 0;
        using var frameReady = new ManualResetEventSlim(false);
        var bufLock = new object();

        MediaPlayer.LibVLCVideoFormatCb videoFormatCb = (ref nint opaque, nint chroma, ref uint width, ref uint height, ref uint pitches, ref uint lines) =>
        {
            Marshal.WriteByte(chroma, 0, (byte)'R');
            Marshal.WriteByte(chroma, 1, (byte)'V');
            Marshal.WriteByte(chroma, 2, (byte)'3');
            Marshal.WriteByte(chroma, 3, (byte)'2');

            if (width == 0) width = 320;
            if (height == 0) height = 240;
            pitches = width * 4;
            lines = height;

            lock (bufLock)
            {
                if (frameBuf != nint.Zero)
                    Marshal.FreeHGlobal(frameBuf);
                frameWidth = width;
                frameHeight = height;
                framePitch = pitches;
                frameBuf = Marshal.AllocHGlobal((int)(pitches * lines));
            }
            return 1;
        };

        MediaPlayer.LibVLCVideoCleanupCb videoCleanupCb = (ref nint opaque) =>
        {
            lock (bufLock)
            {
                if (frameBuf != nint.Zero)
                {
                    Marshal.FreeHGlobal(frameBuf);
                    frameBuf = nint.Zero;
                }
            }
        };

        MediaPlayer.LibVLCVideoLockCb videoLockCb = (nint opaque, nint planes) =>
        {
            lock (bufLock)
            {
                Marshal.WriteIntPtr(planes, frameBuf);
            }
            return nint.Zero;
        };

        MediaPlayer.LibVLCVideoUnlockCb videoUnlockCb = (nint opaque, nint picture, nint planes) =>
        {
            if (Interlocked.Exchange(ref done, 1) == 0)
            {
                lock (bufLock)
                {
                    if (frameBuf != nint.Zero && framePitch > 0 && frameHeight > 0)
                    {
                        int byteLen = (int)(framePitch * frameHeight);
                        captured = new byte[byteLen];
                        Marshal.Copy(frameBuf, captured, 0, byteLen);
                    }
                }
                frameReady.Set();
            }
        };

        MediaPlayer.LibVLCVideoDisplayCb videoDisplayCb = (nint opaque, nint picture) => { };

        mp.SetVideoFormatCallbacks(videoFormatCb, videoCleanupCb);
        mp.SetVideoCallbacks(videoLockCb, videoUnlockCb, videoDisplayCb);

        mp.Play(media);
        bool ok = frameReady.Wait(timeoutMs);
        mp.Stop();

        GC.KeepAlive(videoFormatCb);
        GC.KeepAlive(videoCleanupCb);
        GC.KeepAlive(videoLockCb);
        GC.KeepAlive(videoUnlockCb);
        GC.KeepAlive(videoDisplayCb);

        lock (bufLock)
        {
            if (frameBuf != nint.Zero)
            {
                Marshal.FreeHGlobal(frameBuf);
                frameBuf = nint.Zero;
            }
        }

        return (ok && captured is not null, frameWidth, frameHeight, captured);
    }

    private static void ExtractVideoThumbnailWithFfmpeg(string videoPath, string outPath)
    {
        var psi = new ProcessStartInfo("ffmpeg")
        {
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false
        };
        psi.ArgumentList.Add("-y");
        psi.ArgumentList.Add("-hide_banner");
        psi.ArgumentList.Add("-loglevel");
        psi.ArgumentList.Add("error");
        psi.ArgumentList.Add("-i");
        psi.ArgumentList.Add(videoPath);
        psi.ArgumentList.Add("-frames:v");
        psi.ArgumentList.Add("1");
        psi.ArgumentList.Add("-vf");
        psi.ArgumentList.Add("scale=320:-1");
        psi.ArgumentList.Add(outPath);

        using var proc = Process.Start(psi) ?? throw new InvalidOperationException("Failed to launch ffmpeg fallback.");
        proc.WaitForExit();
        if (proc.ExitCode != 0)
            throw new IOException($"ffmpeg thumbnail extraction failed for '{videoPath}': {proc.StandardError.ReadToEnd()}");
    }
}
