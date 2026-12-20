using Avalonia;
using Avalonia.Controls.ApplicationLifetimes;
using Avalonia.Markup.Xaml;
using GalleryAvalonia.Cli;

namespace GalleryAvalonia.UI;

public partial class App : Application
{
    public override void Initialize()
    {
        AvaloniaXamlLoader.Load(this);
    }

    public override void OnFrameworkInitializationCompleted()
    {
        if (ApplicationLifetime is IClassicDesktopStyleApplicationLifetime desktop)
        {
            var args = desktop.Args ?? [];
            var opts = CliRunner.ParseOptions(args, startIndex: 0);
            opts.TryGetValue("--db", out var dbPath);
            bool benchScroll = opts.ContainsKey("--bench-scroll");

            desktop.MainWindow = new MainWindow(dbPath, benchScroll, desktop);
        }

        base.OnFrameworkInitializationCompleted();
    }
}
