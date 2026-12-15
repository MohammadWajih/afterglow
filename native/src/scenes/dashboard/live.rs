//! This computer's own numbers for the dashboard: one thread reads them once a
//! second (the busiest programs every two) into a `History` that every
//! monitor's dashboard shares. It reads while a dashboard is the wallpaper,
//! also while it is paused (covered), so its ten minutes of charts are full
//! when the desktop shows again; it stops when no dashboard is left. The
//! busiest list (the dearest read) is only kept up while one is drawing.
//!
//! What it reads is plain counters (load, memory, bytes moved, temperatures)
//! and, on Windows, program names and their load for the busiest list, shown
//! on the wallpaper only: nothing is logged or sent anywhere.

use super::data::{History, Machine, Proc, Sample};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

/// What the reader and the dashboards share
pub struct Shared {
    pub history: Mutex<History>,
    /// when a dashboard last read it (ms since `born`)
    looked: AtomicU64,
    born: Instant,
}

impl Shared {
    /// A dashboard reads the history: this also keeps the busiest list going
    pub fn look(&self) -> std::sync::MutexGuard<'_, History> {
        self.looked.store(self.born.elapsed().as_millis() as u64, Ordering::Relaxed);
        self.history.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn idle(&self) -> bool {
        self.born.elapsed().as_millis() as u64 > self.looked.load(Ordering::Relaxed) + 5000
    }
}

static SHARED: Mutex<Option<(Weak<Shared>, bool)>> = Mutex::new(None);

/// The shared history, its reader started if it isn't running
pub fn open() -> Arc<Shared> {
    let mut slot = SHARED.lock().unwrap_or_else(|p| p.into_inner());
    let existing = slot.as_ref().and_then(|(w, _)| w.upgrade());
    let shared = existing.unwrap_or_else(|| {
        let s = Arc::new(Shared { history: Mutex::new(History::new(reader::machine())), looked: AtomicU64::new(0), born: Instant::now() });
        *slot = Some((Arc::downgrade(&s), false));
        s
    });
    shared.looked.store(shared.born.elapsed().as_millis() as u64, Ordering::Relaxed);
    let running = slot.as_ref().is_some_and(|(_, r)| *r);
    if !running {
        *slot = Some((Arc::downgrade(&shared), true));
        let weak = Arc::downgrade(&shared);
        let _ = std::thread::Builder::new().name("dashboard reader".into()).spawn(move || run(weak));
    }
    shared
}

/// Seconds since 1970 (the frozen clock in tests)
pub fn epoch() -> f64 {
    super::super::clocktime::epoch_ms() / 1000.0
}

fn run(weak: Weak<Shared>) {
    let mut r = reader::Reader::new();
    // rates and loads are differences between two readings: the first needs a second to pass
    std::thread::sleep(Duration::from_millis(1000));
    let mut tick = 0u64;
    loop {
        let Some(shared) = weak.upgrade() else { break };
        let k = epoch().round() as i64;
        let sample = r.sample();
        let procs = if tick % 2 == 0 && !shared.idle() { Some(r.busiest()) } else { None };
        {
            let mut h = shared.history.lock().unwrap_or_else(|p| p.into_inner());
            h.push(k, sample);
            if let Some(p) = procs {
                h.busiest = p;
            }
        }
        drop(shared);
        tick += 1;
        // wake just after the next whole second
        let frac = epoch().fract();
        std::thread::sleep(Duration::from_secs_f64((1.02 - frac).clamp(0.2, 1.02)));
    }
    let mut slot = SHARED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((w, running)) = slot.as_mut() {
        if w.ptr_eq(&weak) {
            *running = false;
        }
    }
}

// ---- Windows ----

#[cfg(windows)]
mod reader {
    use super::{Machine, Proc, Sample};
    use std::collections::HashMap;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Performance::*;
    use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::core::{HSTRING, PCSTR, w};

    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    /// PDH_FMT_NOCAP100: a percentage may pass 100 (summed engines), not cut at it
    const NOCAP100: u32 = 0x8000;

    fn memory() -> Option<MEMORYSTATUSEX> {
        let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut m) }.ok().map(|_| m)
    }

    /// The graphics card with the most memory of its own (the one games use):
    /// its memory in GB and its LUID as the counters name it ("luid_0x..._0x...")
    fn main_card() -> Option<(f64, String)> {
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
        let mut best: Option<(u64, String)> = None;
        for i in 0..8 {
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else { break };
            let Ok(d) = (unsafe { adapter.GetDesc1() }) else { continue };
            let mem = d.DedicatedVideoMemory as u64;
            let luid = format!("luid_0x{:08x}_0x{:08x}", d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart);
            if mem > 0 && best.as_ref().is_none_or(|b| mem > b.0) {
                best = Some((mem, luid));
            }
        }
        best.map(|(m, l)| (m as f64 / GB, l))
    }

    pub fn machine() -> Machine {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let m = memory();
        let mem_gb = m.map_or(0.0, |m| m.ullTotalPhys as f64 / GB);
        Machine { cores, mem_gb, vram_gb: main_card().map(|c| c.0), disk: "disk c:".into(), other: Some("irq") }
    }

    /// A PDH counter: one value, or one per instance (wildcard paths)
    struct Counter(PDH_HCOUNTER);

    pub struct Reader {
        query: Option<PDH_HQUERY>,
        cores: Option<Counter>,
        user: Option<Counter>,
        privileged: Option<Counter>,
        irq: Option<Counter>,
        dpc: Option<Counter>,
        down: Option<Counter>,
        up: Option<Counter>,
        read: Option<Counter>,
        write: Option<Counter>,
        gpu: Option<Counter>,
        vram: Option<Counter>,
        paging: Option<Counter>,
        thermal: Option<Counter>,
        card: Option<String>,
        nvml_temp: Option<Nvml>,
        /// the busiest list: each program's processor time at the last look, and when
        last_times: HashMap<u64, (String, i64)>,
        last_at: Option<std::time::Instant>,
        ncore: usize,
    }

    impl Reader {
        pub fn new() -> Reader {
            let mut query = PDH_HQUERY::default();
            let ok = unsafe { PdhOpenQueryW(None, 0, &mut query) } == 0;
            let query = ok.then_some(query);
            let add = |path: &HSTRING| -> Option<Counter> {
                let q = query?;
                let mut c = PDH_HCOUNTER::default();
                (unsafe { PdhAddEnglishCounterW(q, path, 0, &mut c) } == 0).then_some(Counter(c))
            };
            let r = Reader {
                cores: add(&HSTRING::from(r"\Processor(*)\% Processor Time")),
                user: add(&HSTRING::from(r"\Processor(_Total)\% User Time")),
                privileged: add(&HSTRING::from(r"\Processor(_Total)\% Privileged Time")),
                irq: add(&HSTRING::from(r"\Processor(_Total)\% Interrupt Time")),
                dpc: add(&HSTRING::from(r"\Processor(_Total)\% DPC Time")),
                down: add(&HSTRING::from(r"\Network Interface(*)\Bytes Received/sec")),
                up: add(&HSTRING::from(r"\Network Interface(*)\Bytes Sent/sec")),
                read: add(&HSTRING::from(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec")),
                write: add(&HSTRING::from(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec")),
                gpu: add(&HSTRING::from(r"\GPU Engine(*)\Utilization Percentage")),
                vram: add(&HSTRING::from(r"\GPU Adapter Memory(*)\Dedicated Usage")),
                paging: add(&HSTRING::from(r"\Paging File(_Total)\% Usage")),
                thermal: add(&HSTRING::from(r"\Thermal Zone Information(*)\Temperature")),
                query,
                card: main_card().map(|c| c.1),
                nvml_temp: Nvml::open(),
                last_times: HashMap::new(),
                last_at: None,
                ncore: std::thread::available_parallelism().map_or(1, |n| n.get()),
            };
            if let Some(q) = r.query {
                unsafe { PdhCollectQueryData(q) };
            }
            r
        }

        fn one(c: &Option<Counter>) -> Option<f64> {
            let c = c.as_ref()?;
            let mut v = PDH_FMT_COUNTERVALUE::default();
            let ok = unsafe { PdhGetFormattedCounterValue(c.0, PDH_FMT(PDH_FMT_DOUBLE.0 | NOCAP100), None, &mut v) } == 0;
            (ok && v.CStatus == 0).then(|| unsafe { v.Anonymous.doubleValue })
        }

        /// Every instance of a wildcard counter: (name, value)
        fn many(c: &Option<Counter>) -> Vec<(String, f64)> {
            let Some(c) = c.as_ref() else { return Vec::new() };
            let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | NOCAP100);
            let (mut size, mut n) = (0u32, 0u32);
            unsafe { PdhGetFormattedCounterArrayW(c.0, fmt, &mut size, &mut n, None) };
            if size == 0 {
                return Vec::new();
            }
            // the items, then their names, in one buffer (8-byte aligned)
            let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if unsafe { PdhGetFormattedCounterArrayW(c.0, fmt, &mut size, &mut n, Some(items)) } != 0 {
                return Vec::new();
            }
            let items = unsafe { std::slice::from_raw_parts(items, n as usize) };
            items
                .iter()
                .filter(|i| i.FmtValue.CStatus == 0)
                .map(|i| (unsafe { i.szName.to_string() }.unwrap_or_default(), unsafe { i.FmtValue.Anonymous.doubleValue }))
                .collect()
        }

        pub fn sample(&mut self) -> Sample {
            if let Some(q) = self.query {
                unsafe { PdhCollectQueryData(q) };
            }
            let pct = |v: Option<f64>| v.map(|v| (v / 100.0).clamp(0.0, 1.0));
            // cores: the numbered instances, in order
            let mut cores: Vec<(usize, f64)> = Self::many(&self.cores).into_iter().filter_map(|(n, v)| n.parse::<usize>().ok().map(|i| (i, (v / 100.0).clamp(0.0, 1.0)))).collect();
            cores.sort_by_key(|c| c.0);
            let cores: Vec<f64> = cores.into_iter().map(|c| c.1).collect();
            let cpu = (!cores.is_empty()).then(|| cores.iter().sum::<f64>() / cores.len() as f64);
            let user = pct(Self::one(&self.user));
            let irq = match (Self::one(&self.irq), Self::one(&self.dpc)) {
                (Some(a), Some(b)) => pct(Some(a + b)),
                _ => None,
            };
            // privileged time includes interrupts and DPCs: the system part is the rest
            let system = pct(Self::one(&self.privileged)).map(|p| (p - irq.unwrap_or(0.0)).max(0.0));
            let sum = |c: &Option<Counter>| {
                let v = Self::many(c);
                (!v.is_empty()).then(|| v.iter().map(|x| x.1).sum::<f64>())
            };
            // the main card's load: its busiest kind of engine (Task Manager's way)
            let gpu = self.card.as_ref().and_then(|card| {
                let mut by_kind: HashMap<String, f64> = HashMap::new();
                for (name, v) in Self::many(&self.gpu) {
                    if !name.to_lowercase().contains(card.as_str()) {
                        continue;
                    }
                    let kind = name.rsplit("engtype_").next().unwrap_or("").to_string();
                    *by_kind.entry(kind).or_default() += v;
                }
                (!by_kind.is_empty()).then(|| (by_kind.values().cloned().fold(0.0, f64::max) / 100.0).clamp(0.0, 1.0))
            });
            let vram = self.card.as_ref().and_then(|card| {
                let v: Vec<f64> = Self::many(&self.vram).into_iter().filter(|(n, _)| n.to_lowercase().contains(card.as_str())).map(|x| x.1).collect();
                (!v.is_empty()).then(|| v.iter().sum::<f64>() / GB)
            });
            let m = memory();
            let mut perf = PERFORMANCE_INFORMATION { cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
            let cache = unsafe { K32GetPerformanceInfo(&mut perf, perf.cb) }.as_bool().then(|| perf.SystemCache as f64 * perf.PageSize as f64 / GB);
            let swap_gb = m.map_or(0.0, |m| (m.ullTotalPageFile.saturating_sub(m.ullTotalPhys)) as f64 / GB);
            let swap = Self::one(&self.paging).map(|p| p / 100.0 * swap_gb);
            let (mut free, mut total) = (0u64, 0u64);
            let disk = unsafe { GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut total), Some(&mut free)) }.ok().and_then(|_| (total > 0).then(|| 1.0 - free as f64 / total as f64));
            // the thermal zones' warmest, in kelvin (missing on many PCs: then no cpu temperature)
            let cpu_temp = Self::many(&self.thermal).into_iter().map(|x| x.1 - 273.15).filter(|v| *v > 5.0 && *v < 130.0).fold(None, |a: Option<f64>, v| Some(a.map_or(v, |a| a.max(v))));
            Sample {
                cores,
                cpu,
                user,
                system,
                other: irq,
                gpu,
                mem: m.map(|m| (m.ullTotalPhys - m.ullAvailPhys) as f64 / GB),
                cache,
                swap,
                vram,
                down: sum(&self.down),
                up: sum(&self.up),
                read: Self::one(&self.read),
                write: Self::one(&self.write),
                cpu_temp,
                gpu_temp: self.nvml_temp.as_ref().and_then(Nvml::temperature),
                disk,
                uptime: Some(unsafe { GetTickCount64() } as f64 / 1000.0),
            }
        }

        /// The busiest programs, by name (all of a program's processes together)
        pub fn busiest(&mut self) -> Vec<Proc> {
            let now = std::time::Instant::now();
            let Some(list) = processes() else { return Vec::new() };
            let secs = self.last_at.map(|t| now.duration_since(t).as_secs_f64());
            let mut by_name: HashMap<String, (f64, f64)> = HashMap::new();
            let mut times = HashMap::new();
            for p in list {
                if p.pid == 0 {
                    continue; // the idle process
                }
                let busy = match (secs, self.last_times.get(&p.pid)) {
                    (Some(s), Some((name, t))) if *name == p.name && s > 0.0 => (p.time - t).max(0) as f64 / 1e7 / s / self.ncore as f64,
                    _ => 0.0,
                };
                let e = by_name.entry(p.name.clone()).or_default();
                e.0 += busy;
                e.1 += p.private as f64 / GB;
                times.insert(p.pid, (p.name, p.time));
            }
            self.last_times = times;
            self.last_at = Some(now);
            let mut v: Vec<Proc> = by_name.into_iter().map(|(name, (cpu, mem))| Proc { name, cpu, mem }).collect();
            v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.mem.total_cmp(&a.mem)));
            v.truncate(10);
            v
        }
    }

    impl Drop for Reader {
        fn drop(&mut self) {
            if let Some(q) = self.query {
                unsafe { PdhCloseQuery(q) };
            }
        }
    }

    struct ProcInfo {
        pid: u64,
        name: String,
        /// processor time so far, 100 ns
        time: i64,
        /// private working set, bytes
        private: u64,
    }

    /// Every process: one call to NtQuerySystemInformation (SystemProcessInformation),
    /// read at the offsets Windows has kept since Vista (64-bit)
    fn processes() -> Option<Vec<ProcInfo>> {
        type Query = unsafe extern "system" fn(u32, *mut u8, u32, *mut u32) -> i32;
        let ntdll = unsafe { LoadLibraryW(w!("ntdll.dll")) }.ok()?;
        let f = unsafe { GetProcAddress(ntdll, PCSTR(c"NtQuerySystemInformation".as_ptr() as *const u8)) }?;
        let query: Query = unsafe { std::mem::transmute(f) };
        let mut size = 1u32 << 20;
        let mut buf: Vec<u64>;
        loop {
            buf = vec![0u64; size as usize / 8];
            let mut need = 0u32;
            let status = unsafe { query(5, buf.as_mut_ptr() as *mut u8, size, &mut need) };
            if status == 0 {
                break;
            }
            // STATUS_INFO_LENGTH_MISMATCH: grow and try again
            if status as u32 == 0xC000_0004 && size < (64 << 20) {
                size = need.max(size * 2) + 65536;
                continue;
            }
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 8) };
        let rd = |o: usize, n: usize| -> u64 {
            let mut v = 0u64;
            for i in 0..n {
                v |= (bytes[o + i] as u64) << (8 * i);
            }
            v
        };
        let mut out = Vec::new();
        let mut at = 0usize;
        loop {
            if at + 0x100 > bytes.len() {
                break;
            }
            let next = rd(at, 4) as usize;
            let private = rd(at + 0x08, 8);
            let user = rd(at + 0x28, 8) as i64;
            let kernel = rd(at + 0x30, 8) as i64;
            let name_len = rd(at + 0x38, 2) as usize;
            let name_ptr = rd(at + 0x40, 8) as usize;
            let pid = rd(at + 0x50, 8);
            let name = if name_ptr != 0 && name_len > 0 {
                let s = unsafe { std::slice::from_raw_parts(name_ptr as *const u16, name_len / 2) };
                let n = String::from_utf16_lossy(s);
                n.strip_suffix(".exe").or_else(|| n.strip_suffix(".EXE")).unwrap_or(&n).to_lowercase()
            } else {
                String::new()
            };
            if !name.is_empty() {
                out.push(ProcInfo { pid, name, time: user + kernel, private });
            }
            if next == 0 {
                break;
            }
            at += next;
        }
        Some(out)
    }

    /// NVIDIA's management library, when the driver has it: only the temperature
    struct Nvml {
        device: *mut std::ffi::c_void,
        temp: unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32,
    }
    unsafe impl Send for Nvml {}

    impl Nvml {
        fn open() -> Option<Nvml> {
            type Init = unsafe extern "C" fn() -> i32;
            type Handle = unsafe extern "C" fn(u32, *mut *mut std::ffi::c_void) -> i32;
            let lib = unsafe { LoadLibraryW(w!("nvml.dll")) }.ok()?;
            let get = |name: &std::ffi::CStr| unsafe { GetProcAddress(lib, PCSTR(name.as_ptr() as *const u8)) };
            let init: Init = unsafe { std::mem::transmute(get(c"nvmlInit_v2")?) };
            let handle: Handle = unsafe { std::mem::transmute(get(c"nvmlDeviceGetHandleByIndex_v2")?) };
            let temp = unsafe { std::mem::transmute::<_, unsafe extern "C" fn(*mut std::ffi::c_void, u32, *mut u32) -> i32>(get(c"nvmlDeviceGetTemperature")?) };
            if unsafe { init() } != 0 {
                return None;
            }
            let mut device = std::ptr::null_mut();
            (unsafe { handle(0, &mut device) } == 0).then_some(Nvml { device, temp })
        }
        fn temperature(&self) -> Option<f64> {
            let mut t = 0u32;
            (unsafe { (self.temp)(self.device, 0, &mut t) } == 0 && t > 0).then_some(t as f64)
        }
    }
}

// ---- macOS: the processor, memory, disk and uptime (no graphics card, temperatures or busiest list yet) ----

#[cfg(target_os = "macos")]
mod reader {
    use super::{Machine, Proc, Sample};
    use std::ffi::{CString, c_char, c_int, c_void};

    #[allow(non_camel_case_types)]
    type mach_port_t = u32;
    unsafe extern "C" {
        fn mach_host_self() -> mach_port_t;
        fn mach_task_self() -> mach_port_t;
        fn host_processor_info(host: mach_port_t, flavor: c_int, count: *mut u32, info: *mut *mut i32, info_count: *mut u32) -> c_int;
        fn host_statistics64(host: mach_port_t, flavor: c_int, info: *mut i32, count: *mut u32) -> c_int;
        fn vm_deallocate(task: mach_port_t, address: usize, size: usize) -> c_int;
        fn sysctlbyname(name: *const c_char, oldp: *mut c_void, oldlenp: *mut usize, newp: *mut c_void, newlen: usize) -> c_int;
        // (the 64-bit-inode struct: on Intel Macs that is its own symbol)
        #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
        fn statfs(path: *const c_char, buf: *mut u8) -> c_int;
    }
    const PROCESSOR_CPU_LOAD_INFO: c_int = 2;
    const HOST_VM_INFO64: c_int = 4;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;

    fn sysctl_u64(name: &str) -> Option<u64> {
        let n = CString::new(name).ok()?;
        let mut v = 0u64;
        let mut len = 8usize;
        (unsafe { sysctlbyname(n.as_ptr(), &mut v as *mut u64 as *mut c_void, &mut len, std::ptr::null_mut(), 0) } == 0).then_some(if len == 4 { v & 0xffff_ffff } else { v })
    }

    pub fn machine() -> Machine {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mem_gb = sysctl_u64("hw.memsize").map_or(0.0, |b| b as f64 / GB);
        Machine { cores, mem_gb, vram_gb: None, disk: "disk /".into(), other: None }
    }

    pub struct Reader {
        /// per core: user, system, idle, nice ticks at the last look
        last: Vec<[u64; 4]>,
    }

    impl Reader {
        pub fn new() -> Reader {
            let mut r = Reader { last: Vec::new() };
            r.ticks();
            r
        }

        fn ticks(&mut self) -> Option<Vec<[f64; 3]>> {
            let (mut n, mut info, mut count) = (0u32, std::ptr::null_mut::<i32>(), 0u32);
            if unsafe { host_processor_info(mach_host_self(), PROCESSOR_CPU_LOAD_INFO, &mut n, &mut info, &mut count) } != 0 {
                return None;
            }
            let raw = unsafe { std::slice::from_raw_parts(info as *const u32, count as usize) };
            let now: Vec<[u64; 4]> = (0..n as usize).map(|i| [raw[i * 4] as u64, raw[i * 4 + 1] as u64, raw[i * 4 + 2] as u64, raw[i * 4 + 3] as u64]).collect();
            unsafe { vm_deallocate(mach_task_self(), info as usize, count as usize * 4) };
            let out = (self.last.len() == now.len()).then(|| {
                now.iter()
                    .zip(&self.last)
                    .map(|(a, b)| {
                        let d = |i: usize| a[i].wrapping_sub(b[i]) as f64;
                        let total = (d(0) + d(1) + d(2) + d(3)).max(1.0);
                        [(d(0) + d(3)) / total, d(1) / total, 1.0 - d(2) / total]
                    })
                    .collect()
            });
            self.last = now;
            out
        }

        pub fn sample(&mut self) -> Sample {
            let per = self.ticks().unwrap_or_default();
            let n = per.len().max(1) as f64;
            let cores: Vec<f64> = per.iter().map(|c| c[2].clamp(0.0, 1.0)).collect();
            let (cpu, user, system) = if per.is_empty() { (None, None, None) } else { (Some(cores.iter().sum::<f64>() / n), Some(per.iter().map(|c| c[0]).sum::<f64>() / n), Some(per.iter().map(|c| c[1]).sum::<f64>() / n)) };
            // memory in use as Activity Monitor counts it: app (internal minus purgeable), wired, compressed
            let mut vm = [0i32; 64];
            let mut count = 38u32;
            let page = sysctl_u64("hw.pagesize").unwrap_or(16384) as f64;
            let mem = (unsafe { host_statistics64(mach_host_self(), HOST_VM_INFO64, vm.as_mut_ptr(), &mut count) } == 0).then(|| {
                let u = |i: usize| vm[i] as u32 as f64;
                // vm_statistics64 as 32-bit words: wire_count 3, purgeable_count 22, compressor_page_count 32, internal_page_count 35
                let (wire, purgeable, internal, compressed) = (u(3), u(22), u(35), u(32));
                (internal - purgeable + wire + compressed).max(0.0) * page / GB
            });
            let disk = {
                // struct statfs (64-bit inode): f_bsize at 0 (u32), f_blocks at 8, f_bfree at 16, f_bavail at 24
                let mut buf = [0u8; 2168];
                let root = CString::new("/").unwrap();
                (unsafe { statfs(root.as_ptr(), buf.as_mut_ptr()) } == 0).then(|| {
                    let rd = |o: usize| u64::from_le_bytes(buf[o..o + 8].try_into().unwrap()) as f64;
                    let (blocks, avail) = (rd(8), rd(24));
                    if blocks > 0.0 { 1.0 - avail / blocks } else { 0.0 }
                })
            };
            let boot = {
                let n = CString::new("kern.boottime").unwrap();
                let mut tv = [0i64; 2];
                let mut len = 16usize;
                (unsafe { sysctlbyname(n.as_ptr(), tv.as_mut_ptr() as *mut c_void, &mut len, std::ptr::null_mut(), 0) } == 0).then_some(tv[0] as f64)
            };
            Sample { cores, cpu, user, system, mem, disk, uptime: boot.map(|b| super::epoch() - b), ..Default::default() }
        }

        pub fn busiest(&mut self) -> Vec<Proc> {
            Vec::new()
        }
    }
}

// ---- anything else: nothing to read ----

#[cfg(not(any(windows, target_os = "macos")))]
mod reader {
    use super::{Machine, Proc, Sample};
    pub fn machine() -> Machine {
        Machine { cores: std::thread::available_parallelism().map_or(1, |n| n.get()), mem_gb: 0.0, vram_gb: None, disk: "disk".into(), other: None }
    }
    pub struct Reader;
    impl Reader {
        pub fn new() -> Reader {
            Reader
        }
        pub fn sample(&mut self) -> Sample {
            Sample::default()
        }
        pub fn busiest(&mut self) -> Vec<Proc> {
            Vec::new()
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    /// Prints this PC's readings: cargo test --lib live_dashboard -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_dashboard_readings() {
        let mut r = super::reader::Reader::new();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let t0 = std::time::Instant::now();
        let s = r.sample();
        let one = t0.elapsed();
        let _ = r.busiest();
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let t1 = std::time::Instant::now();
        let busy = r.busiest();
        let procs = t1.elapsed();
        let m = super::reader::machine();
        println!("machine: {} cores, {:.1} GB, vram {:?} GB", m.cores, m.mem_gb, m.vram_gb);
        println!("cpu {:?} user {:?} system {:?} irq {:?}, {} cores", s.cpu, s.user, s.system, s.other, s.cores.len());
        println!("gpu {:?} vram {:?} mem {:?} cache {:?} swap {:?}", s.gpu, s.vram, s.mem, s.cache, s.swap);
        println!("net {:?}/{:?} disk {:?}/{:?} temps {:?}/{:?} disk use {:?} up {:?}", s.down, s.up, s.read, s.write, s.cpu_temp, s.gpu_temp, s.disk, s.uptime);
        println!("busiest ({} programs): {}", busy.len(), busy.iter().take(5).map(|p| format!("{} {:.1}%", p.name, p.cpu * 100.0)).collect::<Vec<_>>().join(", "));
        println!("one sample {one:?}, the process list {procs:?}");
        assert!(s.cpu.is_some() && s.mem.is_some());
    }
}

