using System.Text.Json;
using GalleryAvalonia.Deduplication;
using GalleryAvalonia.Editing;
using GalleryAvalonia.Indexing;
using GalleryAvalonia.Media;
using GalleryAvalonia.Platform;
using GalleryAvalonia.Watching;

namespace GalleryAvalonia.Cli;

public static class CliRunner
{
    private static readonly HashSet<string> Subcommands = new(StringComparer.OrdinalIgnoreCase)
    {
        "index",
        "thumbnails",
        "playback-bench",
        "dedup",
        "watch",
        "trash-test",
        "sibling-test"
    };

    public static bool IsCliCommand(string[] args) =>
        args.Length > 0 && Subcommands.Contains(args[0]);

    public static async Task<int> RunAsync(string[] args)
    {
        var cmd = args[0].ToLowerInvariant();
        var opts = ParseOptions(args, startIndex: 1);

        try
        {
            switch (cmd)
            {
                case "index":
                {
                    var corpus = Require(opts, "--corpus");
                    var db = Require(opts, "--db");
                    int count = MediaIndexer.IndexCorpus(corpus, db);
                    Console.WriteLine($"indexed={count}");
                    return 0;
                }
                case "thumbnails":
                {
                    var corpus = Require(opts, "--corpus");
                    var manifest = Require(opts, "--manifest");
                    var outDir = Require(opts, "--out");
                    MediaPipeline.GenerateThumbnails(corpus, manifest, outDir);
                    Console.WriteLine("thumbnails=ok");
                    return 0;
                }
                case "playback-bench":
                {
                    var still = Require(opts, "--still");
                    var video = Require(opts, "--video");
                    var cache = Require(opts, "--cache");
                    int trials = opts.TryGetValue("--trials", out var tStr) && int.TryParse(tStr, out var tVal) && tVal > 0
                        ? tVal
                        : 5;
                    var result = MediaPipeline.RunPlaybackBench(still, video, cache, trials);
                    Console.WriteLine(JsonSerializer.Serialize(result));
                    return 0;
                }
                case "dedup":
                {
                    var corpus = Require(opts, "--corpus");
                    var db = Require(opts, "--db");
                    var outPath = Require(opts, "--out");
                    var groups = Blake3Deduplicator.RunDedup(corpus, db, outPath);
                    Console.WriteLine($"duplicate_groups={groups.Count}");
                    return 0;
                }
                case "watch":
                {
                    var dir = Require(opts, "--dir");
                    var db = Require(opts, "--db");
                    var readyFile = Require(opts, "--ready-file");
                    using var cts = new CancellationTokenSource();
                    Console.CancelKeyPress += (_, e) =>
                    {
                        e.Cancel = true;
                        cts.Cancel();
                    };
                    AppDomain.CurrentDomain.ProcessExit += (_, _) => cts.Cancel();
                    await LiveFolderWatcher.RunAsync(dir, db, readyFile, cts.Token);
                    return 0;
                }
                case "trash-test":
                {
                    var filesArg = Require(opts, "--files");
                    var files = filesArg.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
                    PlatformTrash.MoveToTrash(files);
                    Console.WriteLine($"trashed={files.Length}");
                    return 0;
                }
                case "sibling-test":
                {
                    var original = Require(opts, "--original");
                    var db = Require(opts, "--db");
                    var sibPath = SiblingEditor.CreateAiEditSibling(original, db);
                    Console.WriteLine($"sibling={sibPath}");
                    return 0;
                }
                default:
                    Console.Error.WriteLine($"Unknown subcommand: {cmd}");
                    return 1;
            }
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Error in '{cmd}': {ex.Message}");
            Console.Error.WriteLine(ex.StackTrace);
            return 1;
        }
    }

    public static Dictionary<string, string> ParseOptions(string[] args, int startIndex)
    {
        var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        for (int i = startIndex; i < args.Length; i++)
        {
            var token = args[i];
            if (token.StartsWith("--", StringComparison.Ordinal))
            {
                if (i + 1 < args.Length && !args[i + 1].StartsWith("--", StringComparison.Ordinal))
                {
                    map[token] = args[i + 1];
                    i++;
                }
                else
                {
                    map[token] = "true";
                }
            }
        }
        return map;
    }

    private static string Require(Dictionary<string, string> opts, string key)
    {
        if (!opts.TryGetValue(key, out var val) || string.IsNullOrWhiteSpace(val))
            throw new ArgumentException($"Missing required argument: {key}");
        return val;
    }
}
