//! Measures what a running Viper Companion costs your PC.
//!
//!     cargo run --release --example footprint -- [seconds] [flyout-cycles]
//!
//! Reports CPU time used while idle (from the kernel's cycle counter), memory,
//! threads, handles and GDI/USER objects. With `flyout-cycles` it first opens
//! and closes the flyout that many times to check nothing leaks.

use std::ptr::null_mut;
use std::time::Duration;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone, Copy)]
struct Snap {
    cycles: u64,
    private_kb: usize,
    working_set_kb: usize,
    threads: u32,
    handles: u32,
    gdi: u32,
    user: u32,
}

fn find_pid() -> Option<u32> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        let mut pid = None;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            if String::from_utf16_lossy(&e.szExeFile[..len]).eq_ignore_ascii_case("ViperCompanion.exe") {
                pid = Some(e.th32ProcessID);
                break;
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        pid
    }
}

fn thread_count(pid: u32) -> u32 {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut n = 0;
        let mut ok = Thread32First(snap, &mut e) != 0;
        while ok {
            if e.th32OwnerProcessID == pid {
                n += 1;
            }
            ok = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        n
    }
}

fn snap(h: HANDLE, pid: u32) -> Snap {
    unsafe {
        let mut cycles = 0u64;
        QueryProcessCycleTime(h, &mut cycles);
        let mut m: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        m.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        GetProcessMemoryInfo(h, &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb);
        let mut handles = 0;
        GetProcessHandleCount(h, &mut handles);
        Snap {
            cycles,
            private_kb: m.PrivateUsage / 1024,
            working_set_kb: m.WorkingSetSize / 1024,
            threads: thread_count(pid),
            handles,
            gdi: GetGuiResources(h, GR_GDIOBJECTS),
            user: GetGuiResources(h, GR_USEROBJECTS),
        }
    }
}

struct Find {
    pid: u32,
    class: Vec<u16>,
    found: HWND,
}

unsafe extern "system" fn enum_cb(h: HWND, l: LPARAM) -> BOOL {
    let f = &mut *(l as *mut Find);
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    if pid == f.pid {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(h, buf.as_mut_ptr(), 64) as usize;
        if buf[..n] == f.class[..] {
            f.found = h;
            return 0;
        }
    }
    1
}

fn find_window(pid: u32, class: &str) -> HWND {
    let mut f = Find { pid, class: class.encode_utf16().collect(), found: null_mut() };
    unsafe { EnumWindows(Some(enum_cb), &mut f as *mut _ as LPARAM) };
    f.found
}

fn print(label: &str, s: &Snap) {
    println!(
        "{label:<8} private {:>6} KB | working set {:>6} KB | threads {:>2} | handles {:>4} | GDI {:>3} | USER {:>3}",
        s.private_kb, s.working_set_kb, s.threads, s.handles, s.gdi, s.user
    );
}

fn main() {
    let args: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let secs = args.first().copied().unwrap_or(60);
    let cycles = args.get(1).copied().unwrap_or(0);

    let Some(pid) = find_pid() else {
        eprintln!("Viper Companion is not running.");
        std::process::exit(1);
    };
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if h.is_null() {
        eprintln!("Could not open the process.");
        std::process::exit(1);
    }

    if cycles > 0 {
        let before = snap(h, pid);
        let main = find_window(pid, "ViperCompanionMain");
        for _ in 0..cycles {
            unsafe { PostMessageW(main, WM_APP + 3, 0, 0) };
            std::thread::sleep(Duration::from_millis(450));
            let fly = find_window(pid, "ViperCompanionFlyout");
            if !fly.is_null() {
                unsafe { PostMessageW(fly, WM_KEYDOWN, 0x1B, 0) };
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        std::thread::sleep(Duration::from_secs(2));
        println!("Flyout opened and closed {cycles} times:");
        print("before", &before);
        print("after", &snap(h, pid));
        println!();
    }

    println!("Measuring {secs} s of idle...");
    let a = snap(h, pid);
    std::thread::sleep(Duration::from_secs(secs));
    let b = snap(h, pid);
    let used = b.cycles - a.cycles;
    // Cycles -> time at a nominal 3 GHz; per minute of wall time.
    let ms_per_min = used as f64 / 3.0e6 * 60.0 / secs as f64;
    println!("CPU: {used} cycles in {secs} s  ≈ {ms_per_min:.2} ms of CPU per minute ({:.5}% of one core)", ms_per_min / 600.0);
    print("now", &b);
    unsafe { CloseHandle(h) };
}
