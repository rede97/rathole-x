using System;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Net;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace RatholeXSetup
{
    internal static class Texts
    {
        internal static string Pick(string en, string zh)
        {
            return CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "zh" ? zh : en;
        }
    }

    internal abstract class SetupForm : Form
    {
        protected static readonly Color Muted = SystemInformation.HighContrast
            ? SystemColors.WindowText : Color.FromArgb(73, 88, 105);
        private readonly Font headingFont;
        private readonly Font sectionFont;
        private readonly Label heading, intro, feedback;
        private readonly Button submit, cancel;
        private readonly Panel viewport;
        private readonly TextBox resultPath;
        private readonly Label pathLabel;
        private readonly string progress, failure;
        private bool busy;
        protected readonly TableLayoutPanel Fields, Result;

        protected SetupForm(bool installing)
        {
            SuspendLayout();
            AutoScaleDimensions = new SizeF(96, 96);
            AutoScaleMode = AutoScaleMode.Dpi;
            Font = SystemFonts.MessageBoxFont;
            headingFont = new Font(Font.FontFamily, Font.Size + 6, FontStyle.Bold);
            sectionFont = new Font(Font, FontStyle.Bold);
            BackColor = SystemColors.Window;
            ForeColor = SystemColors.WindowText;
            StartPosition = FormStartPosition.CenterScreen;
            ClientSize = new Size(660, installing ? 560 : 320);
            MinimumSize = new Size(540, 280);
            Text = installing ? Texts.Pick("rathole-x Setup", "安装 rathole-x")
                              : Texts.Pick("Uninstall rathole-x", "卸载 rathole-x");
            progress = installing ? Texts.Pick("Installing and starting the service…", "正在安装并启动服务…")
                                  : Texts.Pick("Removing the service…", "正在移除服务…");
            failure = installing ? Texts.Pick("Installation failed", "安装失败")
                                 : Texts.Pick("Uninstall failed", "卸载失败");

            var layout = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1, RowCount = 5 };
            layout.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            layout.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
            layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            layout.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            heading = Caption("", new Padding(24, 20, 24, 0));
            heading.Font = headingFont;
            intro = Caption("", new Padding(24, 5, 24, 8));
            intro.ForeColor = Muted;
            layout.Controls.Add(heading, 0, 0);
            layout.Controls.Add(intro, 0, 1);

            // Keep the action bar reachable even on a short, high-DPI desktop.
            viewport = new Panel { Dock = DockStyle.Fill, AutoScroll = true, Margin = Padding.Empty };
            Fields = Page();
            Result = Page();
            Result.Visible = false;
            viewport.Controls.Add(Fields);
            viewport.Controls.Add(Result);
            layout.Controls.Add(viewport, 0, 2);
            feedback = Caption("", new Padding(24, 5, 24, 9));
            feedback.Name = "feedback";
            feedback.MinimumSize = new Size(0, Font.Height);
            layout.Controls.Add(feedback, 0, 3);

            var actions = new FlowLayoutPanel {
                Dock = DockStyle.Fill, AutoSize = true, FlowDirection = FlowDirection.RightToLeft,
                BackColor = SystemColors.Control, Padding = new Padding(16, 12, 24, 12), Margin = Padding.Empty
            };
            cancel = ActionButton("cancel", Texts.Pick("Cancel", "取消"));
            cancel.Click += delegate { Close(); };
            CancelButton = cancel;
            submit = ActionButton("submit", installing ? Texts.Pick("Install and start", "安装并启动")
                                                       : Texts.Pick("Uninstall", "卸载"));
            submit.Click += Submit;
            actions.Controls.Add(cancel);
            actions.Controls.Add(submit);
            layout.Controls.Add(actions, 0, 4);
            Controls.Add(layout);

            resultPath = new TextBox { Name = "resultPath", ReadOnly = true };
            var copyPath = ActionButton("copyPath", Texts.Pick("Copy path", "复制路径"));
            copyPath.Click += delegate { Copy(resultPath.Text, false); };
            pathLabel = Field(Result, installing ? Texts.Pick("Configuration", "配置文件") : Texts.Pick("Backup", "备份文件"),
                              Line(resultPath, copyPath));
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                headingFont.Dispose();
                sectionFont.Dispose();
            }
            base.Dispose(disposing);
        }

        protected void Describe(string title, string description)
        {
            heading.Text = title;
            intro.Text = description;
        }

        private static TableLayoutPanel Page()
        {
            var page = new TableLayoutPanel {
                Dock = DockStyle.Top, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink,
                ColumnCount = 2, Padding = new Padding(24, 0, 24, 10), Margin = Padding.Empty
            };
            page.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
            page.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            return page;
        }

        protected static Label Caption(string text, Padding margin)
        {
            return new Label {
                Text = text, AutoSize = true, UseMnemonic = false, Margin = margin,
                Anchor = AnchorStyles.Left | AnchorStyles.Right, TextAlign = ContentAlignment.MiddleLeft
            };
        }

        protected static Button ActionButton(string name, string text)
        {
            return new Button {
                Name = name, Text = text, AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink,
                MinimumSize = new Size(76, 29), UseVisualStyleBackColor = true,
                Padding = new Padding(7, 1, 7, 1), Margin = new Padding(8, 0, 0, 0)
            };
        }

        // The editor takes the remaining width; secondary controls keep their native preferred size.
        protected static TableLayoutPanel Line(Control editor, params Control[] trailing)
        {
            var line = new TableLayoutPanel {
                ColumnCount = 1 + trailing.Length, RowCount = 1, AutoSize = true,
                AutoSizeMode = AutoSizeMode.GrowAndShrink
            };
            line.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            editor.Anchor = AnchorStyles.Left | AnchorStyles.Right;
            editor.Margin = Padding.Empty;
            line.Controls.Add(editor, 0, 0);
            foreach (Control item in trailing)
            {
                line.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
                item.Anchor = AnchorStyles.Left;
                line.Controls.Add(item, line.Controls.Count, 0);
            }
            return line;
        }

        protected static Label Field(TableLayoutPanel page, string text, Control editor)
        {
            int row = page.RowCount++;
            var label = Caption(text, new Padding(0, 10, 18, 0));
            editor.Anchor = AnchorStyles.Left | AnchorStyles.Right;
            editor.Margin = new Padding(0, 10, 0, 0);
            page.Controls.Add(label, 0, row);
            page.Controls.Add(editor, 1, row);
            return label;
        }

        protected static Label Note(TableLayoutPanel page, string text, bool fullWidth)
        {
            var note = Caption(text, new Padding(0, fullWidth ? 12 : 4, 0, 0));
            note.ForeColor = Muted;
            page.Controls.Add(note, fullWidth ? 0 : 1, page.RowCount++);
            if (fullWidth) page.SetColumnSpan(note, 2);
            return note;
        }

        protected void Section(string text)
        {
            var title = Note(Fields, text, true);
            title.Font = sectionFont;
            title.ForeColor = ForeColor;
            title.Margin = new Padding(0, 18, 0, 0);
        }

        protected void Feedback(string text, bool error)
        {
            feedback.ForeColor = error && !SystemInformation.HighContrast ? Color.Firebrick : ForeColor;
            feedback.Text = text;
        }

        protected void Copy(string text, bool secret)
        {
            if (text.Length == 0) return;
            try
            {
                if (secret)
                {
                    // Ask Windows not to retain or sync the token in clipboard history.
                    var data = new DataObject();
                    data.SetText(text, TextDataFormat.UnicodeText);
                    using (var marker = new MemoryStream(new byte[1]))
                    {
                        data.SetData("ExcludeClipboardContentFromMonitorProcessing", false, marker);
                        Clipboard.SetDataObject(data, true);
                    }
                }
                else Clipboard.SetText(text);
                Feedback(secret ? Texts.Pick("Token copied. Clear the clipboard after pasting.", "令牌已复制。粘贴后请清空剪贴板。")
                                : Texts.Pick("Path copied.", "路径已复制。"), false);
            }
            catch (ExternalException)
            {
                Feedback(Texts.Pick("Clipboard unavailable. Try copying again.", "剪贴板不可用，请重新复制。"), true);
            }
        }

        protected override void OnLoad(EventArgs e)
        {
            base.OnLoad(e);
            var area = Screen.FromControl(this).WorkingArea;
            MinimumSize = new Size(Math.Min(MinimumSize.Width, area.Width), Math.Min(MinimumSize.Height, area.Height));
            Width = Math.Min(Width, area.Width);
            FitPage(Fields);
        }

        private void FitPage(TableLayoutPanel page)
        {
            if (WindowState == FormWindowState.Normal)
                Height = Math.Min(Screen.FromControl(this).WorkingArea.Height, Height - viewport.Height + page.Height);
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (busy) e.Cancel = true;
            base.OnFormClosing(e);
        }

        protected abstract Func<string> Prepare();
        protected abstract void ShowResult(string path);

        private async void Submit(object sender, EventArgs e)
        {
            if (busy) return;
            Func<string> operation = Prepare();
            if (operation == null) return;
            busy = true;
            Fields.Enabled = submit.Enabled = cancel.Enabled = false;
            UseWaitCursor = true;
            Feedback(progress, false);
            string path;
            try
            {
                path = await Task.Run(operation);
            }
            catch (Exception ex)
            {
                Feedback(failure, true);
                MessageBox.Show(this, ex.Message, failure, MessageBoxButtons.OK, MessageBoxIcon.Error);
                return;
            }
            finally
            {
                UseWaitCursor = false;
                Fields.Enabled = submit.Enabled = cancel.Enabled = true;
                busy = false;
            }

            Feedback("", false);
            Fields.Visible = submit.Visible = false;
            cancel.Text = Texts.Pick("Close", "关闭");
            if (path == null) pathLabel.Visible = resultPath.Parent.Visible = false;
            else resultPath.Text = path;
            ShowResult(path);
            Result.Visible = true;
            FitPage(Result);
            cancel.Focus();
        }
    }

    internal sealed class InstallForm : SetupForm
    {
        private readonly RadioButton server, client;
        private readonly TextBox serviceName, controlAddress, forwardName, forwardAddress, token;
        private readonly ComboBox protocol;
        private readonly CheckBox reveal;
        private readonly Button generate, copyToken, copyInstalledToken;
        private readonly Label controlLabel, controlHint, addressLabel, addressHint, tokenHint, nextStep;
        private string otherControl = "", otherAddress = "127.0.0.1:22", otherToken = "";

        internal InstallForm() : base(true)
        {
            Describe(Texts.Pick("Install rathole-x", "安装 rathole-x"),
                     Texts.Pick("Create one Windows service. It starts now and whenever Windows starts.",
                                "创建一个 Windows 服务，安装后立即运行，今后随系统自动启动。"));
            server = new RadioButton { Name = "server", Text = Texts.Pick("Server (public relay)", "服务端（公网机）"),
                                       AutoSize = true, Checked = true, Margin = new Padding(0, 0, 20, 0) };
            client = new RadioButton { Name = "client", Text = Texts.Pick("Client (private host)", "客户端（内网机）"),
                                       AutoSize = true, Margin = Padding.Empty };
            var roles = new FlowLayoutPanel { AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink };
            roles.Controls.Add(server);
            roles.Controls.Add(client);
            Field(Fields, Texts.Pick("This PC", "本机角色"), roles);
            serviceName = new TextBox { Name = "serviceName" };
            Field(Fields, Texts.Pick("Service name", "服务名"), serviceName);
            Note(Fields, Texts.Pick("Unique on this PC. Use A–Z, a–z, 0–9, hyphens or underscores.",
                                   "本机唯一，可用英文字母、数字、短横线和下划线。"), false);
            controlAddress = new TextBox { Name = "controlAddress", Text = "0.0.0.0:2333" };
            controlLabel = Field(Fields, "", controlAddress);
            controlHint = Note(Fields, "", false);

            Section(Texts.Pick("Port forwarding", "端口转发"));
            Note(Fields, Texts.Pick("Use the same forward name, protocol and token on both hosts.",
                                   "两端的转发名、协议和令牌必须完全一致。"), true);
            forwardName = new TextBox { Name = "forwardName", Text = "ssh" };
            protocol = new ComboBox { Name = "protocol", DropDownStyle = ComboBoxStyle.DropDownList,
                                      Width = 82, Margin = new Padding(8, 0, 0, 0) };
            protocol.Items.AddRange(new object[] { "TCP", "UDP" });
            protocol.SelectedIndex = 0;
            Field(Fields, Texts.Pick("Forward name", "转发名"),
                  Line(forwardName, Caption(Texts.Pick("Protocol", "协议"), new Padding(16, 0, 0, 0)), protocol));
            forwardAddress = new TextBox { Name = "forwardAddress", Text = "0.0.0.0:2222" };
            addressLabel = Field(Fields, "", forwardAddress);
            addressHint = Note(Fields, "", false);
            token = new TextBox { Name = "token", UseSystemPasswordChar = true };
            reveal = new CheckBox { Name = "reveal", AutoSize = true, Text = Texts.Pick("Show", "显示"),
                                    Margin = new Padding(10, 0, 0, 0) };
            reveal.CheckedChanged += delegate { token.UseSystemPasswordChar = !reveal.Checked; };
            generate = ActionButton("generate", Texts.Pick("Generate", "重新生成"));
            generate.Click += delegate { GenerateToken(); };
            copyToken = ActionButton("copyToken", Texts.Pick("Copy", "复制"));
            copyToken.Click += delegate { Copy(token.Text, true); };
            Field(Fields, Texts.Pick("Shared token", "共享令牌"), Line(token, reveal, generate, copyToken));
            tokenHint = Note(Fields, "", false);

            nextStep = Note(Result, "", true);
            copyInstalledToken = ActionButton("copyInstalledToken", Texts.Pick("Copy token", "复制令牌"));
            copyInstalledToken.Margin = new Padding(0, 10, 0, 0);
            copyInstalledToken.Click += delegate { Copy(token.Text, true); };
            Result.Controls.Add(copyInstalledToken, 0, Result.RowCount++);
            Result.SetColumnSpan(copyInstalledToken, 2);
            Note(Result, Texts.Pick("To uninstall, find this rathole-x service under Apps in Windows Settings.",
                                   "如需卸载，请在 Windows 设置的“应用”中找到此 rathole-x 服务。"), true);

            foreach (TextBox input in new[] { serviceName, controlAddress, forwardName, forwardAddress, token })
                input.TextChanged += delegate { Feedback("", false); };
            token.TextChanged += delegate { copyToken.Enabled = token.TextLength != 0; };
            protocol.SelectedIndexChanged += delegate { Feedback("", false); };
            GenerateToken();
            DescribeRole();
            server.CheckedChanged += delegate {
                // Keep independent drafts: a generated server token is never a client default.
                reveal.Checked = false;
                Swap(controlAddress, ref otherControl);
                Swap(forwardAddress, ref otherAddress);
                Swap(token, ref otherToken);
                DescribeRole();
            };
            ResumeLayout(true);
            ActiveControl = serviceName;
        }

        private static void Swap(TextBox box, ref string other)
        {
            string value = box.Text;
            box.Text = other;
            other = value;
        }

        private void GenerateToken()
        {
            reveal.Checked = false;
            var bytes = new byte[32];
            using (var rng = new RNGCryptoServiceProvider()) rng.GetBytes(bytes);
            token.Text = Convert.ToBase64String(bytes);
            Array.Clear(bytes, 0, bytes.Length);
        }

        private void DescribeRole()
        {
            generate.Visible = server.Checked;
            if (server.Checked)
            {
                controlLabel.Text = Texts.Pick("Tunnel listener", "隧道监听地址");
                controlHint.Text = Texts.Pick("Clients connect here (e.g. TCP 2333). This is not the SSH port.",
                                              "客户端连接此端口（例如 TCP 2333），不是 SSH 访问入口。");
                addressLabel.Text = Texts.Pick("Published address", "公网监听入口");
                addressHint.Text = Texts.Pick("SSH users connect here (e.g. TCP 2222). 0.0.0.0 listens on all interfaces. Restrict access in the firewall.",
                                              "SSH 用户连接此端口（例如 TCP 2222）。0.0.0.0 监听所有网卡，请在防火墙中限制访问。");
                tokenHint.Text = Texts.Pick("A token was generated for you. You can also enter your own.",
                                            "已自动生成令牌，也可以自行输入。");
            }
            else
            {
                controlLabel.Text = Texts.Pick("Server address", "服务端地址");
                controlHint.Text = Texts.Pick("Enter the server’s tunnel address, e.g. relay.example.com:2333, not the SSH entry port (2222).",
                                              "输入公网机的隧道地址，例如 relay.example.com:2333，不是 SSH 入口端口（2222）。");
                addressLabel.Text = Texts.Pick("Local target", "本地目标");
                addressHint.Text = Texts.Pick("Use the application’s address, e.g. 127.0.0.1:22 for local SSH.",
                                              "填写实际应用地址，例如本机 SSH 的 127.0.0.1:22。");
                tokenHint.Text = Texts.Pick("Paste the token for this forward from the server.", "请粘贴服务端同一转发的令牌。");
            }
        }

        private static bool ValidAddress(string value, bool listener)
        {
            int separator = value.LastIndexOf(':');
            ushort port;
            if (separator <= 0 || !ushort.TryParse(value.Substring(separator + 1), NumberStyles.None,
                                                   CultureInfo.InvariantCulture, out port) || port == 0) return false;
            string host = value.Substring(0, separator);
            UriHostNameType kind = Uri.CheckHostName(host);
            if (kind == UriHostNameType.Dns) return true;
            if (kind == UriHostNameType.IPv6 && !(host[0] == '[' && host[host.Length - 1] == ']')) return false;
            IPAddress ip;
            if (!IPAddress.TryParse(host, out ip)) return false;
            return listener || !(ip.Equals(IPAddress.Any) || ip.Equals(IPAddress.IPv6Any));
        }

        private InstallRequest Invalid(TextBox field, string message)
        {
            Feedback(message, true);
            field.Focus();
            field.SelectAll();
            return null;
        }

        internal InstallRequest ReadRequest()
        {
            if (!Engine.ValidServiceName(serviceName.Text))
                return Invalid(serviceName, Texts.Pick("Choose a name like relay or home. Avoid spaces, version and Windows device names.",
                                                      "请输入服务名，例如 relay 或 home。不能包含空格，也不能使用 version 或 Windows 设备名。"));
            bool listener = server.Checked;
            string control = controlAddress.Text.Trim();
            string address = forwardAddress.Text.Trim();
            if (!ValidAddress(control, listener))
                return Invalid(controlAddress, listener
                    ? Texts.Pick("Enter a tunnel listener as host:port, e.g. 0.0.0.0:2333 (port 1–65535).",
                                 "请按 主机:端口 输入隧道监听地址，例如 0.0.0.0:2333（端口 1–65535）。")
                    : Texts.Pick("Enter your server’s host:port, e.g. relay.example.com:2333 (port 1–65535).",
                                 "请按 主机:端口 输入服务端地址，例如 relay.example.com:2333（端口 1–65535）。"));
            if (string.IsNullOrWhiteSpace(forwardName.Text))
                return Invalid(forwardName, Texts.Pick("Enter a forward name, e.g. ssh. It must match on both hosts.",
                                                      "请输入转发名，例如 ssh。两端的转发名必须相同。"));
            if (!ValidAddress(address, listener))
                return Invalid(forwardAddress, Texts.Pick("Enter the forward address as host:port, with a port from 1 to 65535.",
                                                         "请按 主机:端口 输入转发地址，端口范围为 1–65535。"));
            if (listener && protocol.SelectedIndex == 0 && string.Equals(control, address, StringComparison.OrdinalIgnoreCase))
                return Invalid(forwardAddress, Texts.Pick("Choose a TCP entry address different from the tunnel listener.",
                                                         "TCP 转发入口不能与隧道监听地址相同。"));
            if (string.IsNullOrWhiteSpace(token.Text))
                return Invalid(token, listener ? Texts.Pick("Generate or enter a shared token.", "请生成或输入共享令牌。")
                                               : Texts.Pick("Paste the server’s token for this forward.", "请粘贴服务端同一转发的令牌。"));
            return new InstallRequest {
                ServiceName = serviceName.Text, Role = listener ? "server" : "client", ControlAddress = control,
                ForwardName = forwardName.Text.Trim(), ForwardAddress = address,
                Protocol = protocol.SelectedIndex == 0 ? "tcp" : "udp", Token = token.Text
            };
        }

        protected override Func<string> Prepare()
        {
            reveal.Checked = false;
            var request = ReadRequest();
            if (request == null) return null;
            return delegate { return Engine.Install(request); };
        }

        protected override void ShowResult(string path)
        {
            Describe(Texts.Pick("Service installed", "服务安装成功"),
                     string.Format(Texts.Pick("The Windows service “{0}” is running.", "Windows 服务“{0}”正在运行。"), serviceName.Text));
            copyInstalledToken.Visible = server.Checked;
            nextStep.Text = server.Checked
                ? Texts.Pick("Copy the token before closing. Share it securely with the client and use the same forward name and protocol.",
                             "关闭前请复制令牌，通过安全渠道传给客户端。两端须使用相同的转发名和协议。")
                : Texts.Pick("Check that the server has the same forward name, protocol and token. Test the published port from an authorized device.",
                             "请确认服务端的转发名、协议和令牌与本机一致，然后从获准访问的设备测试公网入口。");
        }
    }

    internal sealed class UninstallForm : SetupForm
    {
        private readonly string serviceName;
        private readonly Label backupNote;

        internal UninstallForm(string name) : base(false)
        {
            serviceName = name;
            Describe(Texts.Pick("Uninstall rathole-x?", "卸载 rathole-x？"),
                     Texts.Pick("Only the following Windows service will be removed. Other services are not affected.",
                                "仅移除以下 Windows 服务，不影响其他服务。"));
            Field(Fields, Texts.Pick("Service name", "服务名"),
                  new TextBox { Name = "serviceName", Text = name, ReadOnly = true });
            Note(Fields, Texts.Pick("This stops the service and disconnects its tunnels. Its configuration will be backed up to a temporary folder if present, then removed from the installation folder.",
                                   "卸载会停止此服务并断开其隧道。如有配置文件，将先备份到临时文件夹，再从安装目录中移除。"), true);
            Note(Fields, Texts.Pick("The backup may contain secret tokens. Keep it private.", "备份可能包含令牌，请妥善保管。"), true);
            backupNote = Note(Result, "", true);
            ResumeLayout(true);
            ActiveControl = (Control)CancelButton;
        }

        protected override Func<string> Prepare()
        {
            return delegate { return Engine.Uninstall(serviceName); };
        }

        protected override void ShowResult(string path)
        {
            Describe(Texts.Pick("Service uninstalled", "服务已卸载"),
                     string.Format(Texts.Pick("The Windows service “{0}” was removed.", "已移除 Windows 服务“{0}”。"), serviceName));
            backupNote.Text = path == null
                ? Texts.Pick("No configuration was available to back up.", "没有可备份的配置文件。")
                : Texts.Pick("The backup is in a temporary folder. Move it to a private location if you want to keep it.",
                             "备份位于临时文件夹。如需保留，请移至安全的私人目录。");
        }
    }
}
