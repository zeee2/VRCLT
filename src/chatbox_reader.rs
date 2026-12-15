//! Screen capture + Vision LLM / Windows local OCR reader for other players'
//! VRChat chatboxes.

use crate::{
    config::Config,
    kagi::{self, Kagi},
    labels::Lang,
    llm::{ChatboxEntry, Llm},
    runtime::Lane,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use image::{ImageFormat, RgbImage, imageops::FilterType};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    io::{BufRead, BufReader, Cursor, Write},
    mem,
    os::windows::process::CommandExt,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    ptr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::mpsc,
    task::{self, JoinHandle},
    time,
};
use windows_sys::Win32::{
    Foundation::*, Graphics::Gdi::*, System::Diagnostics::ToolHelp::*, UI::WindowsAndMessaging::*,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const PW_CLIENTONLY: u32 = 0x00000001;
const PW_RENDERFULLCONTENT: u32 = 0x00000002;
const THUMB_W: usize = 32;
const THUMB_H: usize = 18;
const THUMB_LEN: usize = THUMB_W * THUMB_H;
const MEMORY_TTL: Duration = Duration::from_secs(45);
const MEMORY_MAX: usize = 64;

#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> i32;
}

#[derive(Clone, Default)]
struct ReaderStatus {
    scanning: bool,
    last_error: String,
}

struct ReaderState {
    cfg: Config,
    lane: Option<Arc<Lane>>,
    status: ReaderStatus,
}

#[derive(Clone, Copy)]
enum Trigger {
    Manual,
    Reconfigure,
}

pub struct ChatboxReader {
    state: Arc<Mutex<ReaderState>>,
    tx: mpsc::UnboundedSender<Trigger>,
    task: JoinHandle<()>,
}

impl ChatboxReader {
    pub fn start(
        rt: &tokio::runtime::Handle,
        cfg: Config,
        lane: Option<Arc<Lane>>,
        ctx: egui::Context,
    ) -> Self {
        let state = Arc::new(Mutex::new(ReaderState {
            cfg,
            lane,
            status: ReaderStatus::default(),
        }));
        let (tx, rx) = mpsc::unbounded_channel();
        let worker_state = state.clone();
        let task = rt.spawn(worker_loop(worker_state, rx, ctx));
        Self { state, tx, task }
    }

    pub fn reconfigure(&self, cfg: Config, lane: Option<Arc<Lane>>) {
        {
            let mut s = self.state.lock();
            s.cfg = cfg;
            s.lane = lane;
        }
        let _ = self.tx.send(Trigger::Reconfigure);
    }

    pub fn trigger_scan(&self) {
        let _ = self.tx.send(Trigger::Manual);
    }

    pub fn status(&self) -> (bool, String) {
        let s = self.state.lock();
        (s.status.scanning, s.status.last_error.clone())
    }
}

impl Drop for ChatboxReader {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct ScreenDcGuard(HWND, HDC);
impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.1.is_null() {
            unsafe {
                ReleaseDC(self.0, self.1);
            }
        }
    }
}

struct MemDcGuard(HDC);
impl Drop for MemDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
}

struct BitmapGuard(HBITMAP);
impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0 as HGDIOBJ);
            }
        }
    }
}

fn process_pids(target: &str) -> HashSet<u32> {
    let target = target.trim().to_ascii_lowercase();
    let mut pids = HashSet::new();
    if target.is_empty() {
        return pids;
    }
    let name = if target.ends_with(".exe") {
        target
    } else {
        format!("{target}.exe")
    };
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return pids;
        }
        let guard = HandleGuard(snap);
        let mut entry: PROCESSENTRY32W = mem::zeroed();
        entry.dwSize = mem::size_of_val(&entry) as u32;
        let mut ok = Process32FirstW(guard.0, &mut entry);
        while ok != 0 {
            let n = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..n]).eq_ignore_ascii_case(&name) {
                pids.insert(entry.th32ProcessID);
            }
            ok = Process32NextW(guard.0, &mut entry);
        }
    }
    pids
}

struct WindowSearch {
    pids: HashSet<u32>,
    best: Option<(HWND, i64)>,
}

unsafe extern "system" fn enum_process_windows(hwnd: HWND, lparam: LPARAM) -> i32 {
    let search = unsafe { &mut *(lparam as *mut WindowSearch) };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if !search.pids.contains(&pid) {
        return 1;
    }
    if unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
        return 1;
    }
    let mut rect: RECT = unsafe { mem::zeroed() };
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return 1;
    }
    let w = (rect.right - rect.left) as i64;
    let h = (rect.bottom - rect.top) as i64;
    if w < 160 || h < 120 {
        return 1;
    }
    let area = w * h;
    if search.best.is_none_or(|(_, best_area)| area > best_area) {
        search.best = Some((hwnd, area));
    }
    1
}

pub fn find_process_window(process_name: &str) -> Option<HWND> {
    let pids = process_pids(process_name);
    if pids.is_empty() {
        return None;
    }
    let mut search = WindowSearch { pids, best: None };
    unsafe {
        EnumWindows(Some(enum_process_windows), &mut search as *mut _ as LPARAM);
    }
    search.best.map(|(hwnd, _)| hwnd)
}

fn sparse_pixels_non_black(bgra: &[u8]) -> bool {
    let total = bgra.len() / 4;
    if total == 0 {
        return false;
    }
    let step = (total / 400).max(1);
    for idx in (0..total).step_by(step) {
        let p = &bgra[idx * 4..idx * 4 + 4];
        if p[0] > 4 || p[1] > 4 || p[2] > 4 {
            return true;
        }
    }
    false
}

fn read_dib(hdc: HDC, bmp: HBITMAP, w: i32, h: i32) -> Result<Vec<u8>> {
    let mut info: BITMAPINFO = unsafe { mem::zeroed() };
    info.bmiHeader.biSize = mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h; // top-down DIB
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;

    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    let lines = unsafe {
        GetDIBits(
            hdc,
            bmp,
            0,
            h as u32,
            buf.as_mut_ptr() as *mut _,
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    ensure!(lines > 0, "Failed to read captured bitmap bits.");
    Ok(buf)
}

pub fn capture_window(hwnd: HWND) -> Result<RgbImage> {
    let mut rect: RECT = unsafe { mem::zeroed() };
    ensure!(
        unsafe { GetClientRect(hwnd, &mut rect) } != 0,
        "Could not query target window size."
    );
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    ensure!(
        w >= 160 && h >= 120,
        "Target window is minimized or too small."
    );

    let screen_dc = ScreenDcGuard(ptr::null_mut(), unsafe { GetDC(ptr::null_mut()) });
    ensure!(!screen_dc.1.is_null(), "Could not open screen DC.");

    let mem_dc = MemDcGuard(unsafe { CreateCompatibleDC(screen_dc.1) });
    ensure!(!mem_dc.0.is_null(), "Could not create memory DC.");

    let bmp = BitmapGuard(unsafe { CreateCompatibleBitmap(screen_dc.1, w, h) });
    ensure!(!bmp.0.is_null(), "Could not allocate capture bitmap.");

    let old_obj = unsafe { SelectObject(mem_dc.0, bmp.0 as HGDIOBJ) };
    ensure!(!old_obj.is_null(), "Could not select capture bitmap.");

    let mut bgra = None;
    let printed = unsafe { PrintWindow(hwnd, mem_dc.0, PW_CLIENTONLY | PW_RENDERFULLCONTENT) };
    if printed != 0
        && let Ok(bits) = read_dib(mem_dc.0, bmp.0, w, h)
        && sparse_pixels_non_black(&bits)
    {
        bgra = Some(bits);
    }

    if bgra.is_none() {
        let mut pt = POINT { x: 0, y: 0 };
        ensure!(
            unsafe { ClientToScreen(hwnd, &mut pt) } != 0,
            "Could not resolve client screen coordinates."
        );
        ensure!(
            unsafe { BitBlt(mem_dc.0, 0, 0, w, h, screen_dc.1, pt.x, pt.y, SRCCOPY) } != 0,
            "Screen capture BitBlt failed."
        );
        let bits = read_dib(mem_dc.0, bmp.0, w, h)?;
        bgra = Some(bits);
    }

    unsafe {
        SelectObject(mem_dc.0, old_obj);
    }

    let bgra = bgra.unwrap();
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in bgra.chunks_exact(4) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    RgbImage::from_raw(w as u32, h as u32, rgb).context("Captured pixel buffer size mismatch.")
}

pub fn encode_resized_png(img: &RgbImage, max_width: u32) -> Result<Vec<u8>> {
    let owned;
    let src = if img.width() > max_width && max_width > 0 {
        let new_h = ((img.height() as u64 * max_width as u64) / img.width() as u64).max(1) as u32;
        owned = image::imageops::resize(img, max_width, new_h, FilterType::Triangle);
        &owned
    } else {
        img
    };
    let mut out = Vec::with_capacity(64 * 1024);
    src.write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .context("Could not encode PNG screenshot.")?;
    Ok(out)
}

pub fn thumbnail_luma(img: &RgbImage) -> [u8; THUMB_LEN] {
    let small = image::imageops::resize(img, THUMB_W as u32, THUMB_H as u32, FilterType::Triangle);
    let mut out = [0u8; THUMB_LEN];
    for (i, px) in small.pixels().enumerate().take(THUMB_LEN) {
        let [r, g, b] = px.0;
        out[i] = ((54u32 * r as u32 + 183u32 * g as u32 + 19u32 * b as u32) >> 8) as u8;
    }
    out
}

pub fn frame_changed(prev: &[u8; THUMB_LEN], curr: &[u8; THUMB_LEN]) -> bool {
    let mut sum = 0u64;
    let mut hot = 0usize;
    for (&a, &b) in prev.iter().zip(curr.iter()) {
        let diff = a.abs_diff(b);
        sum += diff as u64;
        if diff > 14 {
            hot += 1;
        }
    }
    let mean_diff = sum as f64 / THUMB_LEN as f64;
    let hot_ratio = hot as f64 / THUMB_LEN as f64;
    mean_diff >= 2.0 || hot_ratio >= 0.015
}

const OCR_PS_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Storage.Streams.DataWriter, Windows.Foundation, ContentType=WindowsRuntime]
[void][Windows.Globalization.Language, Windows.Foundation, ContentType=WindowsRuntime]

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function AwaitOp($op, [Type]$t) {
    $m = $asTaskGeneric.MakeGenericMethod($t)
    $task = $m.Invoke($null, @($op))
    $task.Wait()
    return $task.Result
}

$engines = @{}
function GetEngine([string]$tag) {
    if ($engines.ContainsKey($tag)) { return $engines[$tag] }
    $lang = [Windows.Globalization.Language]::new($tag)
    if ([Windows.Media.Ocr.OcrEngine]::IsLanguageSupported($lang)) {
        $eng = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang)
        if ($null -ne $eng) { $engines[$tag] = $eng; return $eng }
    }
    return $null
}

function ScriptScore([string]$text, [string]$tagBase) {
    $hangul = 0; $kana = 0; $han = 0; $latin = 0; $digits = 0; $weird = 0; $nonSpace = 0
    foreach ($ch in $text.ToCharArray()) {
        if ([char]::IsWhiteSpace($ch)) { continue }
        $nonSpace++
        $code = [int]$ch
        if ($code -ge 0xAC00 -and $code -le 0xD7A3) { $hangul++ }
        elseif (($code -ge 0x3040 -and $code -le 0x30FF) -or ($code -ge 0x31F0 -and $code -le 0x31FF)) { $kana++ }
        elseif (($code -ge 0x4E00 -and $code -le 0x9FFF) -or ($code -ge 0x3400 -and $code -le 0x4DBF)) { $han++ }
        elseif (($code -ge 0x41 -and $code -le 0x5A) -or ($code -ge 0x61 -and $code -le 0x7A)) { $latin++ }
        elseif ([char]::IsDigit($ch)) { $digits++ }
        elseif ($ch -in @('.', ',', '!', '?', '~', '-', ':', "'", '"', '(', ')', [char]0x3001, [char]0x3002, [char]0xFF01, [char]0xFF1F, [char]0x2026)) { }
        else { $weird++ }
    }
    if ($nonSpace -eq 0) { return -1e6 }
    $asciiWords = ([regex]::Matches($text, '\b[A-Za-z]{2,}\b')).Count
    $weirdPenalty = $weird * 6.0

    if ($tagBase -eq 'ko') {
        $ratio = $hangul / [double]$nonSpace
        return ($hangul * 3.8 * (0.4 + $ratio) + $asciiWords * 2.0 - $han * 3.0 - $digits * 2.0 - $weirdPenalty)
    }
    if ($tagBase -eq 'ja') {
        $native = $kana + $han
        $ratio = $native / [double]$nonSpace
        $singleLatin = ([regex]::Matches($text, '\b[A-Za-z]{1,2}\b')).Count
        return ($kana * 4.2 * (0.4 + $ratio) + $han * 2.4 * (0.3 + $ratio) + $asciiWords * 1.5 - $singleLatin * 2.0 - $digits * 1.5 - $weirdPenalty)
    }
    if ($tagBase -eq 'zh') {
        $ratio = $han / [double]$nonSpace
        return ($han * 3.2 * (0.4 + $ratio) + $asciiWords * 1.5 - $weirdPenalty)
    }
    return ($asciiWords * 4.0 + $latin * 0.6 - ($hangul + $kana + $han) * 4.0 - $weirdPenalty * 1.5)
}

function RecognizeBitmapBest($bmp, [string[]]$tags) {
    $bestLines = @()
    $bestScore = -1e9
    foreach ($tag in $tags) {
        $eng = GetEngine ([string]$tag)
        if ($null -eq $eng) { continue }
        $res = AwaitOp ($eng.RecognizeAsync($bmp)) ([Windows.Media.Ocr.OcrResult])
        $lines = [System.Collections.Generic.List[string]]::new()
        foreach ($l in $res.Lines) {
            $txt = $l.Text.Trim()
            if ($txt.Length -gt 0) { $lines.Add($txt) }
        }
        $joined = ($lines -join ' ')
        if ($joined.Length -eq 0) { continue }
        $tagBase = ($tag.Split('-')[0]).ToLowerInvariant()
        $score = ScriptScore $joined $tagBase
        if ($score -gt $bestScore) {
            $bestScore = $score
            $bestLines = @($lines)
        }
    }
    return $bestLines
}

function ResolveTags([string[]]$reqLangs) {
    if ($reqLangs.Count -ge 1 -and $reqLangs[0] -eq 'auto') {
        $skipBase = ''
        if ($reqLangs.Count -ge 2 -and $reqLangs[1]) {
            $skipBase = ($reqLangs[1].ToString().Split('-')[0]).ToLowerInvariant()
        }
        $avail = @([Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages | ForEach-Object { $_.LanguageTag })
        $filtered = @($avail | Where-Object { ($_.Split('-')[0]).ToLowerInvariant() -ne $skipBase })
        if ($filtered.Count -gt 0) { return $filtered }
        return $avail
    }
    return $reqLangs
}

$utf8 = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = $utf8
[Console]::OutputEncoding = $utf8
$in = [System.IO.StreamReader]::new([Console]::OpenStandardInput(), $utf8)
$out = [System.IO.StreamWriter]::new([Console]::OpenStandardOutput(), $utf8)
$out.AutoFlush = $true

while ($null -ne ($line = $in.ReadLine())) {
    if ([string]::IsNullOrWhiteSpace($line)) { continue }
    try {
        $req = $line | ConvertFrom-Json
        $tags = ResolveTags @($req.langs)
        $results = [System.Collections.Generic.List[object]]::new()
        $items = if ($req.b64_list) { @($req.b64_list) } else { @() }
        foreach ($b64 in $items) {
            $bytes = [System.Convert]::FromBase64String([string]$b64)
            $mem = [Windows.Storage.Streams.InMemoryRandomAccessStream]::new()
            $writer = [Windows.Storage.Streams.DataWriter]::new($mem)
            try {
                $writer.WriteBytes($bytes)
                [void](AwaitOp ($writer.StoreAsync()) ([uint32]))
                $mem.Seek(0)
                $decoder = AwaitOp ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($mem)) ([Windows.Graphics.Imaging.BitmapDecoder])
                $bmp = AwaitOp ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
                try {
                    $lines = RecognizeBitmapBest $bmp $tags
                    $results.Add(@($lines))
                } finally {
                    if ($null -ne $bmp) { $bmp.Dispose() }
                }
            } finally {
                if ($null -ne $writer) { $writer.Dispose() }
                if ($null -ne $mem) { $mem.Dispose() }
            }
        }
        $resp = @{ results = $results.ToArray(); error = '' } | ConvertTo-Json -Compress -Depth 5
        $out.WriteLine($resp)
    } catch {
        $resp = @{ results = @(); error = $_.Exception.Message } | ConvertTo-Json -Compress
        $out.WriteLine($resp)
    }
}
"#;

pub struct OcrWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl OcrWorker {
    pub fn spawn() -> Result<Self> {
        let utf16: Vec<u8> = OCR_PS_SCRIPT
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let encoded = STANDARD.encode(utf16);
        let mut child = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Could not start Windows OCR worker.")?;
        let stdin = child.stdin.take().context("Missing OCR worker stdin.")?;
        let stdout = BufReader::new(child.stdout.take().context("Missing OCR worker stdout.")?);
        Ok(Self {
            child,
            stdin,
            stdout,
        })
    }

    pub fn recognize_batch_pngs(
        &mut self,
        pngs: &[Vec<u8>],
        langs: &[String],
    ) -> Result<Vec<Vec<String>>> {
        if pngs.is_empty() {
            return Ok(Vec::new());
        }
        let b64_list: Vec<String> = pngs.iter().map(|bytes| STANDARD.encode(bytes)).collect();
        let req = json!({
            "b64_list": b64_list,
            "langs": langs,
        })
        .to_string();
        writeln!(self.stdin, "{req}").context("Failed to send batch to OCR worker.")?;
        self.stdin.flush().context("Failed to flush OCR batch.")?;

        let mut raw_reply = Vec::new();
        let read = self
            .stdout
            .read_until(b'\n', &mut raw_reply)
            .context("Failed reading OCR worker response.")?;
        ensure!(read > 0, "Windows OCR worker exited unexpectedly.");

        let reply = String::from_utf8(raw_reply)
            .context("Windows OCR worker returned non-UTF-8 output.")?;
        let trimmed = reply.trim().trim_start_matches('\u{feff}');
        let v: Value = serde_json::from_str(trimmed).context("Invalid OCR worker JSON.")?;
        let err = v["error"].as_str().unwrap_or("").trim();
        if !err.is_empty() {
            bail!("Windows OCR error: {err}");
        }
        let results = v["results"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| {
                entry
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str())
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<String>>()
            })
            .collect();
        Ok(results)
    }
}

impl Drop for OcrWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn resolve_ocr_langs(configured: &str, target_lang: &str, source_lang: &str) -> Vec<String> {
    let trimmed = configured.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return vec!["auto".into(), target_lang.trim().to_owned()];
    }
    if trimmed.eq_ignore_ascii_case("configured") {
        let src = source_lang.trim();
        if src.is_empty() {
            return vec!["auto".into(), target_lang.trim().to_owned()];
        }
        let mapped = match src.to_ascii_lowercase().as_str() {
            "en" => "en-US",
            "ja" => "ja",
            "ko" => "ko",
            "zh-hans" => "zh-Hans",
            "zh-hant" => "zh-Hant",
            _ => src,
        };
        return vec![mapped.to_owned()];
    }
    vec![trimmed.to_owned()]
}

pub fn filter_ocr_noise(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        let t = line.trim();
        let char_count = t.chars().count();
        if char_count <= 1 {
            continue;
        }
        // Ignore pure digits / clocks / FPS counters like "90 FPS", "12:34", "144ms"
        let has_letter = t.chars().any(|c| c.is_alphabetic());
        if !has_letter {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        let non_space: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
        if (non_space.ends_with("fps") || non_space.ends_with("ms") || non_space.ends_with("hz"))
            && non_space
                .trim_end_matches("fps")
                .trim_end_matches("ms")
                .trim_end_matches("hz")
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.')
        {
            continue;
        }
        if !out.iter().any(|existing| existing == t) {
            out.push(t.to_owned());
        }
    }
    out
}

pub fn is_already_target_language(text: &str, target_lang: &str) -> bool {
    let base = target_lang
        .trim()
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let t = text.trim();
    if t.is_empty() || base.is_empty() {
        return false;
    }
    let mut hangul = 0usize;
    let mut kana = 0usize;
    let mut han = 0usize;
    let mut ascii_alpha = 0usize;
    let mut other_alpha = 0usize;
    for ch in t.chars() {
        match ch as u32 {
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3 => hangul += 1,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => kana += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            0x41..=0x5A | 0x61..=0x7A => ascii_alpha += 1,
            _ if ch.is_alphabetic() => other_alpha += 1,
            _ => {}
        }
    }
    let long_ascii_word = t
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|w| w.len() >= 4);
    match base.as_str() {
        "ko" => hangul > 0 && kana == 0 && han == 0 && other_alpha == 0 && !long_ascii_word,
        "ja" => kana > 0 && hangul == 0 && other_alpha == 0 && !long_ascii_word,
        "zh" => han > 0 && kana == 0 && hangul == 0 && other_alpha == 0 && !long_ascii_word,
        "en" => ascii_alpha > 0 && hangul == 0 && kana == 0 && han == 0 && other_alpha == 0,
        _ => false,
    }
}

pub fn normalize_key(text: &str) -> String {
    let trimmed = text.trim().trim_matches(|c: char| {
        matches!(
            c,
            '"' | '\'' | '「' | '」' | '『' | '』' | '.' | ',' | '!' | '?' | '。' | '、'
        )
    });
    trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub struct ChatboxMemory {
    items: VecDeque<(Instant, String, String)>,
}

impl Default for ChatboxMemory {
    fn default() -> Self {
        Self {
            items: VecDeque::new(),
        }
    }
}

impl ChatboxMemory {
    pub fn prune(&mut self) {
        while self
            .items
            .front()
            .is_some_and(|(at, _, _)| at.elapsed() > MEMORY_TTL)
        {
            self.items.pop_front();
        }
        while self.items.len() > MEMORY_MAX {
            self.items.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn seen_texts(&mut self) -> Vec<String> {
        self.prune();
        self.items.iter().map(|(_, raw, _)| raw.clone()).collect()
    }

    pub fn is_duplicate(&mut self, text: &str) -> bool {
        self.prune();
        let key = normalize_key(text);
        if key.is_empty() {
            return true;
        }
        let key_chars = key.chars().count();
        self.items.iter().any(|(_, _, seen)| {
            if *seen == key {
                return true;
            }
            if key_chars >= 5 && seen.chars().count() >= 5 {
                return seen.contains(&key) || key.contains(seen.as_str());
            }
            false
        })
    }

    pub fn remember(&mut self, text: &str) {
        self.prune();
        let key = normalize_key(text);
        if key.is_empty() {
            return;
        }
        self.items.retain(|(_, _, seen)| *seen != key);
        self.items
            .push_back((Instant::now(), text.trim().to_owned(), key));
        while self.items.len() > MEMORY_MAX {
            self.items.pop_front();
        }
    }
}

enum CapturedFrame {
    Ready(RgbImage),
    NoWindow,
}

async fn worker_loop(
    state: Arc<Mutex<ReaderState>>,
    mut rx: mpsc::UnboundedReceiver<Trigger>,
    ctx: egui::Context,
) {
    let ocr_worker: Arc<Mutex<Option<OcrWorker>>> = Arc::new(Mutex::new(None));
    let yolox_detector: Arc<Mutex<Option<crate::yolox::ChatboxYoloxDetector>>> =
        Arc::new(Mutex::new(None));
    let mut cached_llm: Option<(String, String, String, String, String, Arc<Llm>)> = None;
    let mut cached_kagi: Option<(String, String, Arc<Kagi>)> = None;
    let mut memory = ChatboxMemory::default();
    let mut last_target = String::new();
    let mut prev_thumb: Option<[u8; THUMB_LEN]> = None;

    loop {
        let (enabled, interval_secs, target_lang) = {
            let s = state.lock();
            (
                s.cfg.b("/chatbox_reader/enabled"),
                s.cfg.chatbox_reader_interval_sec(),
                s.cfg.s("/inbound/target_language").to_owned(),
            )
        };
        if target_lang != last_target {
            memory.clear();
            prev_thumb = None;
            last_target = target_lang;
        }

        let trigger = if enabled {
            match time::timeout(Duration::from_secs_f64(interval_secs), rx.recv()).await {
                Ok(Some(t)) => Some(t),
                Ok(None) => return,
                Err(_) => None, // periodic auto-watch tick
            }
        } else {
            match rx.recv().await {
                Some(t) => Some(t),
                None => return,
            }
        };

        if matches!(trigger, Some(Trigger::Reconfigure)) {
            continue;
        }
        let manual = matches!(trigger, Some(Trigger::Manual));
        if !manual && !enabled {
            continue;
        }

        let (cfg, lane) = {
            let mut s = state.lock();
            s.status.scanning = true;
            if manual {
                s.status.last_error.clear();
            }
            (s.cfg.clone(), s.lane.clone())
        };
        ctx.request_repaint();

        let outcome = run_single_scan(
            &cfg,
            lane,
            manual,
            &mut prev_thumb,
            &mut memory,
            &ocr_worker,
            &yolox_detector,
            &mut cached_llm,
            &mut cached_kagi,
        )
        .await;

        {
            let mut s = state.lock();
            s.status.scanning = false;
            match outcome {
                Ok(()) => s.status.last_error.clear(),
                Err(err) => {
                    s.status.last_error = format!("{err:#}");
                }
            }
        }
        ctx.request_repaint();
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_single_scan(
    cfg: &Config,
    lane: Option<Arc<Lane>>,
    manual: bool,
    prev_thumb: &mut Option<[u8; THUMB_LEN]>,
    memory: &mut ChatboxMemory,
    ocr_worker: &Arc<Mutex<Option<OcrWorker>>>,
    yolox_detector: &Arc<Mutex<Option<crate::yolox::ChatboxYoloxDetector>>>,
    cached_llm: &mut Option<(String, String, String, String, String, Arc<Llm>)>,
    cached_kagi: &mut Option<(String, String, Arc<Kagi>)>,
) -> Result<()> {
    let lang_ui = Lang::new(cfg.s("/ui/lang"));
    let process = cfg.chatbox_reader_process().to_owned();
    let capture_res = task::spawn_blocking(move || -> Result<CapturedFrame> {
        let Some(hwnd) = find_process_window(&process) else {
            return Ok(CapturedFrame::NoWindow);
        };
        let img = capture_window(hwnd)?;
        Ok(CapturedFrame::Ready(img))
    })
    .await
    .context("Screen capture task panicked.")??;

    let img = match capture_res {
        CapturedFrame::NoWindow => {
            if manual {
                bail!(
                    "{}",
                    lang_ui.t(
                        "대상 게임 창을 찾을 수 없습니다.",
                        "Target window is not open.",
                        "対象アプリのウィンドウが見つかりません。",
                        "未找到目标游戏窗口。",
                    )
                );
            }
            return Ok(());
        }
        CapturedFrame::Ready(img) => img,
    };

    let thumb = thumbnail_luma(&img);
    if !manual
        && prev_thumb
            .as_ref()
            .is_some_and(|prev| !frame_changed(prev, &thumb))
    {
        return Ok(());
    }
    *prev_thumb = Some(thumb);

    let target_lang = cfg.s("/inbound/target_language").to_owned();
    ensure!(!target_lang.trim().is_empty(), "Select a target language.");

    let mode = cfg.chatbox_reader_mode().to_owned();
    let recent_seen = memory.seen_texts();

    let entries = if mode == "vision" {
        if !cfg.llm_ready() {
            bail!(
                "{}",
                lang_ui.t(
                    "Vision 모드는 설정에서 LLM API 키와 모델이 필요합니다.",
                    "Vision mode requires an LLM API key and model in Settings.",
                    "Vision モードには設定で LLM API キーとモデルが必要です。",
                    "Vision 模式需要在设置中填写 LLM API 密钥和模型。",
                )
            );
        }
        let png = encode_resized_png(&img, 960)?;
        let llm = get_or_build_llm(cfg, cached_llm)?;
        llm.read_and_translate_chatboxes(&png, &target_lang, &recent_seen)
            .await?
    } else if mode == "yolox_ocr" {
        let model_path = crate::yolox::resolve_model_path_with_config(
            cfg.s("/chatbox_reader/yolox_model_path"),
            Some(&Config::path()),
        );
        if !model_path.is_file() {
            bail!(
                "{}",
                match lang_ui {
                    Lang::Ko => format!(
                        "로컬 YOLOX 모델 파일을 찾을 수 없습니다: {}",
                        model_path.display()
                    ),
                    Lang::Ja => format!(
                        "ローカル YOLOX モデルが見つかりません: {}",
                        model_path.display()
                    ),
                    Lang::Zh => format!("未找到本地 YOLOX 模型文件: {}", model_path.display()),
                    Lang::En =>
                        format!("Local YOLOX model file not found: {}", model_path.display()),
                }
            );
        }
        let conf = cfg.chatbox_reader_yolox_confidence();
        let ocr_langs = resolve_ocr_langs(
            cfg.s("/chatbox_reader/ocr_language"),
            &target_lang,
            cfg.s("/outbound/target_language"),
        );
        let detector_ref = yolox_detector.clone();
        let worker_ref = ocr_worker.clone();

        let raw_lines = task::spawn_blocking(move || -> Result<Vec<String>> {
            let boxes = {
                let mut det_guard = detector_ref.lock();
                let needs_reload = det_guard
                    .as_ref()
                    .is_none_or(|d| d.path() != model_path.as_path());
                if needs_reload {
                    *det_guard = Some(crate::yolox::ChatboxYoloxDetector::load(&model_path)?);
                }
                let res = det_guard
                    .as_mut()
                    .expect("yolox detector initialized")
                    .detect(&img, conf);
                if res.is_err() {
                    *det_guard = None;
                }
                res?
            };

            if boxes.is_empty() {
                return Ok(Vec::new());
            }

            let mut png_batch = Vec::with_capacity(boxes.len().min(12));
            for b in boxes.into_iter().take(12) {
                let cropped = crate::yolox::crop_for_ocr(&img, b);
                let mut png = Vec::with_capacity(16 * 1024);
                cropped
                    .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
                    .context("Failed to encode cropped chatbox PNG.")?;
                png_batch.push(png);
            }

            let mut guard = worker_ref.lock();
            if guard.is_none() {
                *guard = Some(OcrWorker::spawn()?);
            }
            let batch_lines = match guard
                .as_mut()
                .expect("ocr worker initialized")
                .recognize_batch_pngs(&png_batch, &ocr_langs)
            {
                Ok(res) => res,
                Err(err) => {
                    *guard = None;
                    return Err(err);
                }
            };

            let mut bubble_texts = Vec::with_capacity(batch_lines.len());
            for lines in batch_lines {
                let joined = lines
                    .into_iter()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !joined.is_empty() {
                    bubble_texts.push(joined);
                }
            }
            Ok(bubble_texts)
        })
        .await
        .context("YOLOX OCR task panicked.")??;

        let filtered: Vec<String> = filter_ocr_noise(raw_lines)
            .into_iter()
            .filter(|line| !is_already_target_language(line, &target_lang))
            .filter(|line| !memory.is_duplicate(line))
            .collect();
        if filtered.is_empty() {
            return Ok(());
        }

        if cfg.llm_ready() {
            let llm = get_or_build_llm(cfg, cached_llm)?;
            llm.translate_ocr_chatboxes(&filtered, &target_lang, &recent_seen)
                .await?
        } else if !cfg.key("kagi").is_empty() {
            let kagi = get_or_build_kagi(cfg, cached_kagi)?;
            let mut results = Vec::new();
            for line in filtered {
                let kagi_ref = kagi.clone();
                let dst_lang = target_lang.clone();
                let src_line = line.clone();
                let translated = task::spawn_blocking(move || {
                    kagi_ref.translate(&src_line, "", &dst_lang, &kagi::context(""))
                })
                .await??;
                if !translated.trim().is_empty() {
                    results.push(ChatboxEntry {
                        speaker: String::new(),
                        original: line,
                        translation: translated,
                    });
                }
            }
            results
        } else {
            bail!(
                "{}",
                lang_ui.t(
                    "OCR 번역에는 LLM API 키 또는 Kagi API 키가 필요합니다.",
                    "OCR translation requires an LLM API key or Kagi API key.",
                    "OCR 翻訳には LLM API キーまたは Kagi API キーが必要です。",
                    "OCR 翻译需要 LLM API 密钥或 Kagi API 密钥。",
                )
            );
        }
    } else {
        let ocr_png = encode_resized_png(&img, 1280)?;
        let ocr_langs = resolve_ocr_langs(
            cfg.s("/chatbox_reader/ocr_language"),
            &target_lang,
            cfg.s("/outbound/target_language"),
        );
        let worker_ref = ocr_worker.clone();
        let raw_lines = task::spawn_blocking(move || -> Result<Vec<String>> {
            let mut guard = worker_ref.lock();
            if guard.is_none() {
                *guard = Some(OcrWorker::spawn()?);
            }
            let res = guard
                .as_mut()
                .expect("ocr worker initialized")
                .recognize_batch_pngs(&[ocr_png], &ocr_langs);
            match res {
                Ok(mut batch) => Ok(batch.pop().unwrap_or_default()),
                Err(err) => {
                    *guard = None;
                    Err(err)
                }
            }
        })
        .await
        .context("OCR task panicked.")??;

        let filtered: Vec<String> = filter_ocr_noise(raw_lines)
            .into_iter()
            .filter(|line| !is_already_target_language(line, &target_lang))
            .filter(|line| !memory.is_duplicate(line))
            .collect();
        if filtered.is_empty() {
            return Ok(());
        }

        if cfg.llm_ready() {
            let llm = get_or_build_llm(cfg, cached_llm)?;
            llm.translate_ocr_chatboxes(&filtered, &target_lang, &recent_seen)
                .await?
        } else if !cfg.key("kagi").is_empty() {
            let kagi = get_or_build_kagi(cfg, cached_kagi)?;
            let mut results = Vec::new();
            for line in filtered {
                let kagi_ref = kagi.clone();
                let dst_lang = target_lang.clone();
                let src_line = line.clone();
                let translated = task::spawn_blocking(move || {
                    kagi_ref.translate(&src_line, "", &dst_lang, &kagi::context(""))
                })
                .await??;
                if !translated.trim().is_empty() {
                    results.push(ChatboxEntry {
                        speaker: String::new(),
                        original: line,
                        translation: translated,
                    });
                }
            }
            results
        } else {
            bail!(
                "{}",
                lang_ui.t(
                    "OCR 번역에는 LLM API 키 또는 Kagi API 키가 필요합니다.",
                    "OCR translation requires an LLM API key or Kagi API key.",
                    "OCR 翻訳には LLM API キーまたは Kagi API キーが必要です。",
                    "OCR 翻译需要 LLM API 密钥或 Kagi API 密钥。",
                )
            );
        }
    };

    let Some(lane) = lane else {
        return Ok(());
    };
    for entry in entries {
        if entry.translation.trim().is_empty() || entry.original.trim().is_empty() {
            continue;
        }
        if is_already_target_language(&entry.original, &target_lang) {
            continue;
        }
        if memory.is_duplicate(&entry.original) {
            continue;
        }
        memory.remember(&entry.original);
        lane.inject_chatbox_caption(&entry.speaker, &entry.original, &entry.translation);
    }
    Ok(())
}

fn get_or_build_llm(
    cfg: &Config,
    cache: &mut Option<(String, String, String, String, String, Arc<Llm>)>,
) -> Result<Arc<Llm>> {
    let provider = cfg.llm_provider().to_owned();
    let key = cfg.llm_key();
    let base = cfg.s("/llm/base_url").to_owned();
    let model = cfg.llm_model();
    let style = cfg.llm_style().to_owned();
    let skill_sig = format!(
        "{}|{}|{}",
        style,
        cfg.s("/llm/custom_instructions"),
        cfg.s("/llm/skill_path")
    );
    if let Some((cp, ck, cb, cm, cs, client)) = cache.as_ref()
        && *cp == provider
        && *ck == key
        && *cb == base
        && *cm == model
        && *cs == skill_sig
    {
        return Ok(client.clone());
    }
    let client = Arc::new(Llm::from_config(cfg, cfg.s("/outbound/glossary"))?);
    *cache = Some((provider, key, base, model, skill_sig, client.clone()));
    Ok(client)
}

fn get_or_build_kagi(
    cfg: &Config,
    cache: &mut Option<(String, String, Arc<Kagi>)>,
) -> Result<Arc<Kagi>> {
    let key = cfg.key("kagi");
    let model = cfg.kagi_model().to_owned();
    if let Some((ck, cm, client)) = cache.as_ref()
        && *ck == key
        && *cm == model
    {
        return Ok(client.clone());
    }
    let client = Arc::new(Kagi::new(&key, &model).context("Kagi Translate API key is empty.")?);
    *cache = Some((key, model, client.clone()));
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_and_dedup_memory_suppresses_repeats_and_substrings() {
        let mut mem = ChatboxMemory::default();
        assert!(!mem.is_duplicate("おはよう〜 V睡してた！"));
        mem.remember("おはよう〜 V睡してた！");
        assert!(mem.is_duplicate("  「おはよう〜   V睡してた！」 "));
        assert!(mem.is_duplicate("V睡してた"));
        assert!(!mem.is_duplicate("別のインスタンス行こう"));
    }

    #[test]
    fn frame_diff_detects_real_change_and_ignores_static_frames() {
        let a = [40u8; THUMB_LEN];
        let mut b = a;
        assert!(!frame_changed(&a, &b));
        b[0] = 41;
        b[10] = 41;
        assert!(!frame_changed(&a, &b));
        for px in b.iter_mut().take(30) {
            *px = 120;
        }
        assert!(frame_changed(&a, &b));
    }

    #[test]
    fn same_language_and_noise_filters() {
        let cleaned = filter_ocr_noise(vec![
            "a".into(),
            "90 FPS".into(),
            "12:34".into(),
            "V睡いくね".into(),
            "V睡いくね".into(),
        ]);
        assert_eq!(cleaned, vec!["V睡いくね"]);

        assert!(is_already_target_language("안녕하세요 반가워요", "ko"));
        assert!(!is_already_target_language("おはよう V睡してた", "ko"));
        assert!(is_already_target_language("おはよう！", "ja"));
        assert!(!is_already_target_language("Hello everyone!", "ko"));
        assert!(is_already_target_language("Hello everyone!", "en"));
    }

    #[test]
    fn resolve_ocr_langs_handles_auto_configured_and_explicit_tags() {
        assert_eq!(resolve_ocr_langs("auto", "ko", "ja"), vec!["auto", "ko"]);
        assert_eq!(resolve_ocr_langs("", "ko", "ja"), vec!["auto", "ko"]);
        assert_eq!(resolve_ocr_langs("configured", "ko", "en"), vec!["en-US"]);
        assert_eq!(resolve_ocr_langs("configured", "ko", "ja"), vec!["ja"]);
        assert_eq!(resolve_ocr_langs("configured", "en", "ko"), vec!["ko"]);
        assert_eq!(
            resolve_ocr_langs("configured", "ko", "zh-Hans"),
            vec!["zh-Hans"]
        );
        assert_eq!(
            resolve_ocr_langs("configured", "ko", "zh-Hant"),
            vec!["zh-Hant"]
        );
        assert_eq!(resolve_ocr_langs("configured", "ko", "fr"), vec!["fr"]);
        assert_eq!(
            resolve_ocr_langs("configured", "ko", ""),
            vec!["auto", "ko"]
        );
        assert_eq!(resolve_ocr_langs("ja-JP", "ko", "en"), vec!["ja-JP"]);
    }

    #[test]
    fn ocr_worker_reads_in_memory_png_batch() {
        let img = RgbImage::from_pixel(120, 40, image::Rgb([24, 26, 30]));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .expect("encode png");
        let mut worker = OcrWorker::spawn().expect("spawn ocr worker");
        let res = worker
            .recognize_batch_pngs(&[png], &[String::from("en-US")])
            .expect("batch ocr");
        assert_eq!(res.len(), 1);
    }

    #[test]
    fn ocr_worker_handles_non_ascii_korean_and_japanese_utf8() {
        use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

        let font =
            FontRef::try_from_slice(include_bytes!("../assets/fonts/NotoSansCJKkr-Regular.otf"))
                .expect("bundled CJK font");
        let mut img = RgbImage::from_pixel(760, 140, image::Rgb([24, 26, 30]));
        let size = 46.0_f32;
        let scaled = font.as_scaled(size);
        let mut x = 28.0_f32;
        let baseline = 92.0_f32;
        for ch in "こんにちは 안녕하세요".chars() {
            let g_id = font.glyph_id(ch);
            let glyph = g_id.with_scale_and_position(PxScale::from(size), point(x, baseline));
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                outline.draw(|dx, dy, a| {
                    let px = bounds.min.x as i32 + dx as i32;
                    let py = bounds.min.y as i32 + dy as i32;
                    if px >= 0 && py >= 0 && (px as u32) < img.width() && (py as u32) < img.height()
                    {
                        let p = img.get_pixel_mut(px as u32, py as u32);
                        let alpha = a.clamp(0.0, 1.0);
                        p[0] = ((p[0] as f32) * (1.0 - alpha) + 245.0 * alpha).round() as u8;
                        p[1] = ((p[1] as f32) * (1.0 - alpha) + 247.0 * alpha).round() as u8;
                        p[2] = ((p[2] as f32) * (1.0 - alpha) + 250.0 * alpha).round() as u8;
                    }
                });
            }
            x += scaled.h_advance(g_id);
        }

        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .expect("encode png");
        let mut worker = OcrWorker::spawn().expect("spawn ocr worker");
        let res = worker
            .recognize_batch_pngs(&[png], &[String::from("ja"), String::from("ko")])
            .expect("UTF-8 OCR roundtrip must not fail");
        assert_eq!(res.len(), 1);
        if !res[0].is_empty() {
            let joined = res[0].join(" ");
            assert!(
                joined.chars().any(|c| !c.is_ascii()),
                "expected non-ASCII CJK OCR text, got: {joined:?}"
            );
        }
    }
}
