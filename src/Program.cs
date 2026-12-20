using Avalonia;
using GalleryAvalonia.Cli;
using GalleryAvalonia.UI;

namespace GalleryAvalonia;

public static class Program
{
    [STAThread]
    public static int Main(string[] args)
    {
        if (CliRunner.IsCliCommand(args))
        {
            return CliRunner.RunAsync(args).GetAwaiter().GetResult();
        }

        BuildAvaloniaApp().StartWithClassicDesktopLifetime(args);
        return 0;
    }

    public static AppBuilder BuildAvaloniaApp() =>
        AppBuilder.Configure<App>()
            .UsePlatformDetect()
            .LogToTrace();
}
