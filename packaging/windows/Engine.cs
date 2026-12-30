using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Win32;
using Json = System.Collections.Generic.Dictionary<string, object>;

namespace RatholeXSetup
{
    internal sealed class InstallRequest
    {
        public string ServiceName, Role, ControlAddress, ForwardName, ForwardAddress, Protocol, Token;
    }

    internal static class Engine
    {
        private const string Prefix = "rathole-x-";
        private const string UninstallKey = @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\" + Prefix;
        private const string Cli = "rathole-x.exe";
        private static readonly Assembly Setup = Assembly.GetExecutingAssembly();

        [STAThread]
        private static void Main()
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            try
            {
                // Do not hold the uninstaller's directory open during removal.
                Environment.CurrentDirectory = Folder(Environment.SpecialFolder.ProgramFiles);
                string name = UninstallName(Setup.Location);
                if (name == null) Application.Run(new InstallForm());
                else Application.Run(new UninstallForm(name));
            }
            catch (Exception ex)
            {
                MessageBox.Show(ex.Message, "rathole-x", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        }

        private static string Folder(Environment.SpecialFolder folder)
        {
            string path = Environment.GetFolderPath(folder);
            if (!Path.IsPathRooted(path)) throw new DirectoryNotFoundException(folder.ToString());
            return path;
        }

        internal static bool ValidServiceName(string name)
        {
            return name != null && Regex.IsMatch(name, @"\A[A-Za-z0-9_-]+\z") &&
                !Regex.IsMatch(name, @"\A(version|con|prn|aux|nul|com[1-9]|lpt[1-9])\z",
                    RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
        }

        private static string InstallDir(string name)
        {
            if (!ValidServiceName(name)) throw new ArgumentException(Texts.Pick(
                "Invalid or reserved service name.", "服务名称无效或为保留名称。"));
            return Path.Combine(Folder(Environment.SpecialFolder.ProgramFiles), Prefix + name);
        }

        private static bool SamePath(string a, string b)
        {
            return String.Equals(a, b, StringComparison.OrdinalIgnoreCase);
        }

        // No command-line switches, shortcut arguments or registry values select a target.
        internal static string UninstallName(string executablePath)
        {
            if (!SamePath(Path.GetFileName(executablePath), "Uninstall.exe")) return null;
            string dir = Path.GetDirectoryName(executablePath);
            string leaf = Path.GetFileName(dir);
            if (!leaf.StartsWith(Prefix, StringComparison.OrdinalIgnoreCase)) return null;
            string name = leaf.Substring(Prefix.Length);
            return ValidServiceName(name) && SamePath(dir, InstallDir(name)) ? name : null;
        }

        private static void Extract(string file)
        {
            using (Stream resource = Setup.GetManifestResourceStream(Cli + ".gz"))
            using (var gzip = new GZipStream(resource, CompressionMode.Decompress))
            using (var output = new FileStream(file, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None))
            using (var sha = SHA256.Create())
            using (Stream expected = Setup.GetManifestResourceStream(Cli + ".sha256"))
            {
                gzip.CopyTo(output);
                output.Position = 0;
                byte[] digest = sha.ComputeHash(output);
                if (expected == null || expected.Length != digest.Length)
                    throw new InvalidDataException(Texts.Pick("Missing or invalid checksum.", "校验信息缺失或无效。"));
                foreach (byte value in digest)
                    if (expected.ReadByte() != value) throw new InvalidDataException(Texts.Pick(
                        "The embedded executable is damaged.", "内置程序已损坏。"));
            }
        }

        private static void CreateFreshDirectory(string path)
        {
            if (!CreateDirectory(path, IntPtr.Zero)) throw new Win32Exception(Marshal.GetLastWin32Error());
        }

        private static string WithCli(Func<string, string> action)
        {
            string root = Folder(Environment.SpecialFolder.ProgramFiles);
            // Serialize GUI operations, including the status check immediately before removal.
            using (new FileStream(Path.Combine(root, "rathole-x-setup.lock"), FileMode.CreateNew,
                FileAccess.Write, FileShare.None, 1, FileOptions.DeleteOnClose))
            {
                string stage = Path.Combine(root, ".rathole-x-" + Guid.NewGuid().ToString("N"));
                CreateFreshDirectory(stage);
                try
                {
                    var security = new DirectorySecurity();
                    security.SetSecurityDescriptorSddlForm("D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)");
                    Directory.SetAccessControl(stage, security);
                    string cli = Path.Combine(stage, Cli);
                    Extract(cli);
                    return action(cli);
                }
                finally { Directory.Delete(stage, true); }
            }
        }

        private static Json Run(string cli, string arguments, InstallRequest input = null)
        {
            var serializer = new JavaScriptSerializer();
            byte[] data = input == null ? null : Encoding.UTF8.GetBytes(serializer.Serialize(new {
                control_addr = input.ControlAddress, name = input.ForwardName,
                address = input.ForwardAddress, protocol = input.Protocol, token = input.Token
            }));
            var start = new ProcessStartInfo(cli, arguments + " --json") {
                WorkingDirectory = Path.GetDirectoryName(cli),
                UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8
            };
            start.EnvironmentVariables["PATH"] = Environment.SystemDirectory;
            using (Process child = Process.Start(start))
            {
                var stdout = child.StandardOutput.ReadToEndAsync();
                var stderr = child.StandardError.BaseStream.CopyToAsync(Stream.Null);
                // Framework's StandardInput writer uses the console code page. Write UTF-8 directly.
                try
                {
                    using (Stream stdin = child.StandardInput.BaseStream)
                        if (data != null) stdin.Write(data, 0, data.Length);
                }
                finally
                {
                    // Even on a broken pipe, do not probe status or remove the image while the child runs.
                    child.WaitForExit();
                }
                stderr.GetAwaiter().GetResult();
                string output = stdout.GetAwaiter().GetResult();
                string failure = Texts.Pick("No valid response from rathole-x (exit code ",
                    "rathole-x 未返回有效结果（退出代码 ") + child.ExitCode + Texts.Pick(").", "）。");
                Json reply;
                // Parser errors can include arbitrary fragments of the response. Do not show them.
                try { reply = serializer.Deserialize<Json>(output); }
                catch (ArgumentException) { throw new InvalidDataException(failure); }
                catch (InvalidOperationException) { throw new InvalidDataException(failure); }
                object value;
                if (reply != null && reply.TryGetValue("ok", out value) && Object.Equals(value, true)
                    && child.ExitCode == 0 && reply.TryGetValue("result", out value) && value is Json)
                    return (Json)value;
                if (reply != null && reply.TryGetValue("error", out value) && value is Json &&
                    ((Json)value).TryGetValue("message", out value) && value is string)
                {
                    string message = (string)value;
                    if (input != null && !String.IsNullOrEmpty(input.Token))
                        message = message.Replace(input.Token, "***");
                    throw new InvalidOperationException(message);
                }
                throw new InvalidDataException(failure);
            }
        }

        private static Json Status(string cli, string name)
        {
            return Run(cli, "status --name=" + name);
        }

        private static bool Registered(Json status, string name, string role)
        {
            var service = (Json)status["service"];
            if (!(bool)service["installed"]) return false;
            string config = Path.Combine(Folder(Environment.SpecialFolder.CommonApplicationData),
                "rathole-x", name + ".toml");
            if (!SamePath((string)service["name"], name) || (string)service["role"] != role ||
                !SamePath((string)((Json)status["config"])["path"], config))
                throw new InvalidOperationException(Texts.Pick(
                    "The registered service has a different role or configuration. No service was removed.",
                    "已注册服务的角色或配置路径不匹配，未删除任何服务。"));
            return true;
        }

        private static string Shortcut(string name, string verb)
        {
            return Path.Combine(Folder(Environment.SpecialFolder.CommonPrograms),
                verb + " rathole-x (" + name + ").lnk");
        }

        internal static string Install(InstallRequest request)
        {
            string name = request.ServiceName;
            string dir = InstallDir(name);
            string role = request.Role;
            if (role != "client" && role != "server")
                throw new ArgumentException(Texts.Pick("Invalid role.", "无效的服务角色。"));
            return WithCli(cli => {
                var before = Status(cli, name);
                string shortcut = Shortcut(name, Texts.Pick("Uninstall", "卸载"));
                using (var existing = Registry.LocalMachine.OpenSubKey(UninstallKey + name))
                    if (existing != null || File.Exists(shortcut) || (bool)((Json)before["service"])["installed"] ||
                        (string)((Json)before["config"])["access"] != "missing")
                        throw new InvalidOperationException(Texts.Pick(
                            "This service name is already in use. Choose a different name.",
                            "此服务名称已被占用，请选择其他名称。"));

                // Reserve a fresh directory atomically. Never reuse even an empty installation.
                CreateFreshDirectory(dir);
                string exe = Path.Combine(dir, "Uninstall.exe");
                bool copied = false, linked = false, keyed = false, installed = false;
                Json result;
                try
                {
                    File.Copy(Setup.Location, exe, false);
                    copied = true;
                    string link = Path.Combine(Path.GetDirectoryName(cli), "Uninstall.lnk");
                    CreateShortcut(link, exe);
                    File.Copy(link, shortcut, false);
                    linked = true;
                    using (var key = Registry.LocalMachine.CreateSubKey(UninstallKey + name))
                    {
                        keyed = true;
                        key.SetValue("DisplayName", "rathole-x (" + name + ")");
                        key.SetValue("UninstallString", "\"" + exe + "\"");
                        key.SetValue("InstallLocation", dir);
                        key.SetValue("DisplayIcon", "\"" + exe + "\",0");
                        key.SetValue("NoModify", 1);
                        key.SetValue("NoRepair", 1);
                        key.SetValue("Shortcut", shortcut);
                        key.SetValue("Role", role);
                    }
                    try
                    {
                        result = Run(cli, "service install " + role + " --name=" + name + " --setup-stdin --yes", request);
                        installed = true;
                    }
                    catch (Exception ex)
                    {
                        // A missing reply is not proof that the SCM operation failed. Never roll back a service.
                        try { installed = Registered(Status(cli, name), name, role); }
                        catch (Exception probe)
                        {
                            throw new InvalidOperationException(Texts.Pick(
                                "Could not confirm installation. Check service status before retrying. ",
                                "无法确认安装结果，请在重试前检查服务状态。") + ex.Message + "\n" + probe.Message);
                        }
                        if (!installed) throw;
                        throw new InvalidOperationException(Texts.Pick(
                            "The service is registered, but setup reported an error. Check its status. ",
                            "服务已注册，但安装程序报告错误。请检查服务状态。") + ex.Message);
                    }
                }
                finally
                {
                    if (!installed)
                    {
                        if (keyed) Registry.LocalMachine.DeleteSubKey(UninstallKey + name, false);
                        if (linked) File.Delete(shortcut);
                        if (copied) File.Delete(exe);
                        Directory.Delete(dir);
                    }
                }

                try
                {
                    for (int attempt = 0; attempt < 20; attempt++)
                    {
                        var status = Status(cli, name);
                        if (!Registered(status, name, role)) break;
                        string state = (string)((Json)status["service"])["state"];
                        if (state == "Running" && SamePath((string)result["config"], (string)((Json)status["config"])["path"]))
                            return (string)result["config"];
                        if (state != "StartPending") break;
                        Thread.Sleep(250);
                    }
                    throw new InvalidOperationException(Texts.Pick("Service is not running.", "服务未运行。"));
                }
                catch (Exception ex)
                {
                    throw new InvalidOperationException(Texts.Pick(
                        "Installation completed, but startup could not be confirmed. Check service status. ",
                        "已完成安装，但无法确认服务是否已启动。请检查服务状态。") + ex.Message);
                }
            });
        }

        internal static string Uninstall(string name)
        {
            string dir = InstallDir(name);
            string exe = Path.Combine(dir, "Uninstall.exe");
            return WithCli(cli => {
                string shortcut, role;
                using (var key = Registry.LocalMachine.OpenSubKey(UninstallKey + name))
                {
                    shortcut = key == null ? null : key.GetValue("Shortcut") as string;
                    role = key == null ? null : key.GetValue("Role") as string;
                    if (key == null || (role != "client" && role != "server") ||
                        !SamePath(key.GetValue("UninstallString") as string, "\"" + exe + "\"") ||
                        (!SamePath(shortcut, Shortcut(name, "Uninstall")) && !SamePath(shortcut, Shortcut(name, "卸载"))) ||
                        (File.GetAttributes(dir) & FileAttributes.ReparsePoint) != 0)
                        throw new InvalidOperationException(Texts.Pick(
                            "This installation could not be identified. Nothing was removed.",
                            "无法识别此安装，未删除任何内容。"));
                }
                // Without a registration the CLI would remove a possibly unrelated NAME.toml.
                string backup = null;
                if (Registered(Status(cli, name), name, role))
                {
                    var result = Run(cli, "service uninstall --name=" + name + " --yes");
                    backup = (string)result["backup_path"];
                }
                try
                {
                    if (File.Exists(shortcut) && ShortcutTargets(shortcut, exe)) File.Delete(shortcut);
                    RemoveProgram(exe);
                    Registry.LocalMachine.DeleteSubKey(UninstallKey + name, false);
                    if (Directory.GetFileSystemEntries(dir).Length == 0) Directory.Delete(dir);
                }
                catch (Exception ex)
                {
                    throw new InvalidOperationException(Texts.Pick(
                        "The service is no longer installed, but cleanup was incomplete. ",
                        "服务已卸载，但清理未完成。") + ex.Message + (backup == null ? "" :
                        Texts.Pick("\nConfiguration backup: ", "\n配置备份：") + backup));
                }
                if (backup != null && (!Path.IsPathRooted(backup) || !File.Exists(backup)))
                    throw new IOException(Texts.Pick(
                        "The service was removed, but its configuration backup could not be verified: ",
                        "服务已卸载，但无法确认配置备份：") + backup);
                return backup;
            });
        }

        private static void RemoveProgram(string exe)
        {
            if (!SamePath(exe, Setup.Location))
            {
                File.Delete(exe);
                return;
            }
            // A mapped image cannot be deleted. Vacate the service's path now, and never
            // queue that reusable path for deletion (a reinstall could happen before reboot).
            string retired = Path.Combine(Folder(Environment.SpecialFolder.ProgramFiles),
                Prefix + Guid.NewGuid().ToString("N") + ".tmp");
            File.Move(exe, retired);
            const int DelayUntilReboot = 4;
            if (!MoveFileEx(retired, null, DelayUntilReboot)) throw new Win32Exception(Marshal.GetLastWin32Error());
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool CreateDirectory(string path, IntPtr attributes);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool MoveFileEx(string source, string target, int flags);

        // Use Shell Link COM directly. Never run a shell or resolve a shortcut to launch a program.
        private static void CreateShortcut(string file, string exe)
        {
            var link = (IShellLink)new ShellLink();
            try
            {
                link.SetPath(exe);
                link.SetWorkingDirectory(Folder(Environment.SpecialFolder.ProgramFiles));
                ((IPersistFile)link).Save(file, true);
            }
            finally { Marshal.ReleaseComObject(link); }
        }

        private static bool ShortcutTargets(string file, string exe)
        {
            var link = (IShellLink)new ShellLink();
            try
            {
                ((IPersistFile)link).Load(file, 0);
                var target = new StringBuilder(260);
                link.GetPath(target, target.Capacity, IntPtr.Zero, 0);
                return SamePath(target.ToString(), exe);
            }
            finally { Marshal.ReleaseComObject(link); }
        }

        [ComImport, Guid("00021401-0000-0000-C000-000000000046")]
        private class ShellLink { }

        [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IShellLink
        {
            void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder file, int size, IntPtr data, int flags);
            void GetIDList(out IntPtr list);
            void SetIDList(IntPtr list);
            void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder text, int size);
            void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string text);
            void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder dir, int size);
            void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string dir);
            void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder args, int size);
            void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string args);
            void GetHotkey(out short key);
            void SetHotkey(short key);
            void GetShowCmd(out int cmd);
            void SetShowCmd(int cmd);
            void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder icon, int size, out int index);
            void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string icon, int index);
            void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string path, int reserved);
            void Resolve(IntPtr window, int flags);
            void SetPath([MarshalAs(UnmanagedType.LPWStr)] string path);
        }
    }
}
