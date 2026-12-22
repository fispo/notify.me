use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct SystemStats {
    pub ram_percent: u32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub battery_percent: Option<u8>,
    pub on_ac_power: Option<bool>,
    pub uptime_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemAction {
    Lock,
    ScreenOff,
}

impl SystemAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::ScreenOff => "screen_off",
        }
    }
}

#[cfg(windows)]
pub fn get_system_stats() -> SystemStats {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::SystemInformation::{
        GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };

    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };

    let (ram_percent, ram_used_mb, ram_total_mb) =
        if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
            let total = mem.ullTotalPhys;
            let avail = mem.ullAvailPhys;
            let used = total.saturating_sub(avail);
            const MIB: u64 = 1024 * 1024;
            (
                mem.dwMemoryLoad.min(100),
                used / MIB,
                total / MIB,
            )
        } else {
            (0, 0, 0)
        };

    let mut pwr = SYSTEM_POWER_STATUS::default();
    let (battery_percent, on_ac_power) =
        if unsafe { GetSystemPowerStatus(&mut pwr) }.is_ok() {
            let ac = match pwr.ACLineStatus {
                1 => Some(true),
                0 => Some(false),
                _ => None,
            };
            // BatteryFlag bit 128 means no system battery; BatteryLifePercent 255 means unknown.
            let batt = if (pwr.BatteryFlag & 128) != 0
                || pwr.BatteryLifePercent == 255
                || pwr.BatteryLifePercent > 100
            {
                None
            } else {
                Some(pwr.BatteryLifePercent)
            };
            (batt, ac)
        } else {
            (None, None)
        };

    let uptime_secs = unsafe { GetTickCount64() } / 1000;

    SystemStats {
        ram_percent,
        ram_used_mb,
        ram_total_mb,
        battery_percent,
        on_ac_power,
        uptime_secs,
    }
}

#[cfg(not(windows))]
pub fn get_system_stats() -> SystemStats {
    SystemStats {
        ram_percent: 0,
        ram_used_mb: 0,
        ram_total_mb: 0,
        battery_percent: None,
        on_ac_power: None,
        uptime_secs: 0,
    }
}

#[cfg(windows)]
pub fn execute_system_action(action: SystemAction) -> Result<(), String> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Shutdown::LockWorkStation;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, HWND_BROADCAST, WM_SYSCOMMAND};

    const SC_MONITORPOWER: usize = 0xF170;
    const MONITOR_OFF: isize = 2;

    match action {
        SystemAction::Lock => unsafe { LockWorkStation() }
            .map_err(|_| "Falha ao bloquear a estacao de trabalho".to_string()),
        SystemAction::ScreenOff => {
            unsafe {
                let _ = SendMessageW(
                    HWND_BROADCAST,
                    WM_SYSCOMMAND,
                    Some(WPARAM(SC_MONITORPOWER)),
                    Some(LPARAM(MONITOR_OFF)),
                );
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
pub fn execute_system_action(_action: SystemAction) -> Result<(), String> {
    Err("Acoes de sistema disponiveis apenas no Windows".to_string())
}
