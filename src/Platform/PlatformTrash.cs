using System.Diagnostics;
using System.Runtime.InteropServices;

namespace GalleryAvalonia.Platform;

public static class PlatformTrash
{
    private const uint FO_DELETE = 0x0003;
    private const ushort FOF_SILENT = 0x0004;
    private const ushort FOF_NOCONFIRMATION = 0x0010;
    private const ushort FOF_ALLOWUNDO = 0x0040;
    private const ushort FOF_NOERRORUI = 0x0400;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct SHFILEOPSTRUCTW
    {
        public nint hwnd;
        public uint wFunc;
        [MarshalAs(UnmanagedType.LPWStr)]
        public string pFrom;
        [MarshalAs(UnmanagedType.LPWStr)]
        public string? pTo;
        public ushort fFlags;
        [MarshalAs(UnmanagedType.Bool)]
        public bool fAnyOperationsAborted;
        public nint hNameMappings;
        [MarshalAs(UnmanagedType.LPWStr)]
        public string? lpszProgressTitle;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern int SHFileOperationW(ref SHFILEOPSTRUCTW lpFileOp);

    public static void MoveToTrash(IEnumerable<string> filePaths)
    {
        var fullPaths = filePaths
            .Select(p => Path.GetFullPath(p.Trim()))
            .Where(p => !string.IsNullOrWhiteSpace(p))
            .ToList();

        if (fullPaths.Count == 0)
            return;

        if (OperatingSystem.IsWindows())
        {
            MoveToRecycleBinWindows(fullPaths);
            return;
        }

        if (OperatingSystem.IsMacOS())
        {
            MoveToTrashMacOs(fullPaths);
            return;
        }

        throw new PlatformNotSupportedException("Trash operation is only implemented for Windows and macOS in this PoC.");
    }

    private static void MoveToRecycleBinWindows(List<string> fullPaths)
    {
        foreach (var path in fullPaths)
        {
            if (!File.Exists(path) && !Directory.Exists(path))
                throw new FileNotFoundException($"File to trash does not exist: {path}", path);

            var op = new SHFILEOPSTRUCTW
            {
                hwnd = nint.Zero,
                wFunc = FO_DELETE,
                pFrom = path + "\0\0",
                pTo = null,
                fFlags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
                fAnyOperationsAborted = false,
                hNameMappings = nint.Zero,
                lpszProgressTitle = null
            };

            int result = SHFileOperationW(ref op);
            if (result != 0 || op.fAnyOperationsAborted)
                throw new IOException($"SHFileOperationW failed for '{path}' with code 0x{result:X} (aborted={op.fAnyOperationsAborted}).");
        }
    }

    private static void MoveToTrashMacOs(List<string> fullPaths)
    {
        foreach (var path in fullPaths)
        {
            var escaped = path.Replace("\\", "\\\\").Replace("\"", "\\\"");
            var psi = new ProcessStartInfo("osascript", $"-e 'tell application \"Finder\" to delete POSIX file \"{escaped}\"'")
            {
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                UseShellExecute = false
            };
            using var proc = Process.Start(psi) ?? throw new InvalidOperationException("Failed to start osascript.");
            proc.WaitForExit();
            if (proc.ExitCode != 0)
                throw new IOException($"macOS trash failed for '{path}': {proc.StandardError.ReadToEnd()}");
        }
    }
}
