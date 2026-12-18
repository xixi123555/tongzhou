param(
    [int]$DurationSec = 20,
    [int]$StartDelaySec = 0,
    [int]$Width = 1920,
    [int]$Height = 1200,
    [string]$ResultPath = "$env:TEMP\rf-pattern-result.json"
)

# Fixed host-side pattern shared by remoteFuture and UU comparison runs.
# The large static text block measures clarity; the moving bottom strip exposes frame rate.
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$source = @'
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

public sealed class RemoteExperiencePatternForm : Form
{
    [DllImport("user32.dll")]
    private static extern bool SetProcessDPIAware();

    private readonly Stopwatch elapsed = Stopwatch.StartNew();
    private readonly int durationMs;
    private readonly string resultPath;
    private readonly Timer timer;
    private int frames;
    private long firstFrameMs;
    private Bitmap background;

    public RemoteExperiencePatternForm(int durationSec, int width, int height, string resultPath)
    {
        SetProcessDPIAware();
        durationMs = durationSec * 1000;
        this.resultPath = resultPath;
        Text = "remoteFuture benchmark pattern";
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        Bounds = new Rectangle(0, 0, width, height);
        TopMost = true;
        DoubleBuffered = true;
        ResizeRedraw = true;
        BackColor = Color.FromArgb(22, 27, 34);
        timer = new Timer { Interval = 15 };
        timer.Tick += delegate
        {
            int stripTop = Math.Max(950, ClientSize.Height - 170);
            Invalidate(new Rectangle(0, stripTop, ClientSize.Width, ClientSize.Height - stripTop));
        };
        Shown += delegate
        {
            timer.Start();
            Invalidate();
        };
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        long now = elapsed.ElapsedMilliseconds;
        if (frames == 0) firstFrameMs = now;
        frames++;

        Graphics g = e.Graphics;
        g.SmoothingMode = SmoothingMode.None;
        g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
        int w = ClientSize.Width;
        int h = ClientSize.Height;
        if (background == null || background.Width != w || background.Height != h)
        {
            background = BuildBackground(w, h);
        }
        g.DrawImageUnscaled(background, 0, 0);

        // The animated strip changes every paint; the clock also exposes host time.
        int stripTop = Math.Max(950, h - 170);
        int travel = Math.Max(1, w - 260);
        int phase = (int)(now % 1200);
        int xBar = (int)((long)travel * phase / 1200);
        using (SolidBrush accent = new SolidBrush(Color.FromArgb(255, 160, 30)))
            g.FillRectangle(accent, xBar, stripTop + 16, 210, 56);
        using (SolidBrush cyan = new SolidBrush(Color.FromArgb(30, 190, 225)))
            g.FillRectangle(cyan, w - xBar - 130, stripTop + 78, 100, 34);

        using (Font mono = new Font("Consolas", 22, FontStyle.Bold))
        using (Font small = new Font("Consolas", 10, FontStyle.Regular))
        using (SolidBrush white = new SolidBrush(Color.White))
        using (SolidBrush muted = new SolidBrush(Color.FromArgb(170, 185, 200)))
        {
            double liveMs = elapsed.Elapsed.TotalMilliseconds;
            g.DrawString(String.Format("HOST TIME  {0,9:0.0} ms    PAINT {1,5}    {2}x{3}", liveMs, frames, w, h), mono, white, 36, stripTop + 122);
            g.DrawString("Moving bar + millisecond clock: client recording counts real visible frame changes", small, muted, 38, stripTop + 156);
        }

        if (durationMs > 0 && now >= durationMs)
        {
            timer.Stop();
            WriteResult(now);
            BeginInvoke((Action)Close);
            return;
        }
    }

    private Bitmap BuildBackground(int w, int h)
    {
        Bitmap bitmap = new Bitmap(w, h, PixelFormat.Format32bppRgb);
        using (Graphics g = Graphics.FromImage(bitmap))
        {
            g.Clear(BackColor);
            g.SmoothingMode = SmoothingMode.None;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
            // Static fine text, table rules and 1px stripes expose blur and chroma loss.
            using (Font title = new Font("Consolas", 23, FontStyle.Bold))
            using (Font mono = new Font("Consolas", 13, FontStyle.Regular))
            using (Font small = new Font("Consolas", 10, FontStyle.Regular))
            using (SolidBrush white = new SolidBrush(Color.FromArgb(235, 240, 248)))
            using (SolidBrush muted = new SolidBrush(Color.FromArgb(145, 160, 178)))
            using (Pen line = new Pen(Color.FromArgb(60, 72, 88), 1))
            {
                g.DrawString("remoteFuture / UU REMOTE  -  SAME-MACHINE VISUAL BENCHMARK", title, white, 38, 26);
                g.DrawString("Static text and thin rules for sharpness comparison  |  bottom strip animates for frame-rate measurement", mono, muted, 40, 70);
                g.DrawLine(line, 38, 104, w - 38, 104);

                int columns = Math.Max(1, w / 560);
                int columnWidth = (w - 76) / columns;
                for (int column = 0; column < columns; column++)
                {
                    int x = 38 + column * columnWidth;
                    for (int row = 0; row < 27; row++)
                    {
                        string text = String.Format("C{0} R{1:00}  text-sharpness-0123456789  il1I|O0o  {2:X8}",
                            column + 1, row + 1, unchecked((int)(0x9E3779B9u * (uint)(row + 1 + 37 * column))));
                        g.DrawString(text, mono, white, x, 118 + row * 26);
                    }
                    // Colored text next to narrow rules exposes 4:2:0 and bitrate artifacts.
                    g.DrawRectangle(line, x, 838, columnWidth - 18, 72);
                    using (SolidBrush red = new SolidBrush(Color.FromArgb(235, 70, 70)))
                    using (SolidBrush green = new SolidBrush(Color.FromArgb(60, 210, 110)))
                    using (SolidBrush blue = new SolidBrush(Color.FromArgb(65, 140, 245)))
                    {
                        g.DrawString("Red Green Blue 0123456789", mono, red, x + 8, 846);
                        g.DrawString("Red Green Blue 0123456789", mono, green, x + 8, 866);
                        g.DrawString("Red Green Blue 0123456789", mono, blue, x + 8, 886);
                    }
                }
                for (int i = 0; i < 4; i++)
                {
                    int x = 38 + i * 380;
                    g.DrawString("1px stripes ->  " + new String('|', 30), small, muted, x, 924);
                }
            }
            int stripTop = Math.Max(950, h - 170);
            using (SolidBrush panel = new SolidBrush(Color.FromArgb(8, 12, 18)))
                g.FillRectangle(panel, 0, stripTop, w, h - stripTop);
        }
        return bitmap;
    }

    private void WriteResult(long finishedAtMs)
    {
        double elapsedSec = Math.Max(0.001, (finishedAtMs - firstFrameMs) / 1000.0);
        string json = String.Format(
            "{{\"frames\":{0},\"first_frame_ms\":{1},\"finished_ms\":{2},\"paint_seconds\":{3:0.000},\"paint_fps\":{4:0.00},\"width\":{5},\"height\":{6}}}",
            frames, firstFrameMs, finishedAtMs, elapsedSec, frames / elapsedSec, ClientSize.Width, ClientSize.Height);
        File.WriteAllText(resultPath, json, new UTF8Encoding(false));
    }
}
'@

Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms, System.Drawing
if ($StartDelaySec -gt 0) { Start-Sleep -Seconds $StartDelaySec }
$form = [RemoteExperiencePatternForm]::new($DurationSec, $Width, $Height, $ResultPath)
[System.Windows.Forms.Application]::Run($form)
