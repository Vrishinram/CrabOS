pub mod desktop;
pub mod fb;
pub mod font;
pub mod logo;

use core::sync::atomic::{AtomicBool, Ordering};

use desktop::{Desktop, MonitorData};
use fb::{Framebuffer, WallpaperStyle};

use crate::arch::pit;
use crate::drivers::mouse;
use crate::mm::multiboot::FramebufferInfo;
use crate::sync::IrqSpinLock;
use crate::task::executor::sleep_ms;

static GUI_ACTIVE: AtomicBool = AtomicBool::new(false);
static DIRTY: AtomicBool = AtomicBool::new(true);
static DESKTOP: IrqSpinLock<Option<Desktop>> = IrqSpinLock::new(None);
static FB_RES: IrqSpinLock<Option<(u32, u32, u8)>> = IrqSpinLock::new(None);

pub fn init(info: FramebufferInfo) -> Result<(), &'static str> {
    let fb = Framebuffer::new(info)?;
    let res = (info.width, info.height, info.bpp);
    let mut desk = Desktop::new(fb);
    let mon = MonitorData::capture();
    desk.render(&mon);

    *FB_RES.lock() = Some(res);
    *DESKTOP.lock() = Some(desk);
    GUI_ACTIVE.store(true, Ordering::Release);
    DIRTY.store(false, Ordering::Release);
    Ok(())
}

#[inline]
pub fn is_active() -> bool {
    GUI_ACTIVE.load(Ordering::Acquire)
}

pub fn status_summary() -> Option<(u32, u32, u8, &'static str, &'static str)> {
    let (w, h, bpp) = (*FB_RES.lock())?;
    let desk = DESKTOP.lock();
    let d = desk.as_ref()?;
    Some((w, h, bpp, d.theme_name(), d.wallpaper_name()))
}

#[inline]
pub fn mark_dirty() {
    DIRTY.store(true, Ordering::Release);
}

pub fn terminal_write(s: &str) {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.terminal_write(s);
    }
    mark_dirty();
}

pub fn terminal_clear() {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.terminal_clear();
    }
    mark_dirty();
}

pub fn focus_window(idx: usize) {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.focus_window(idx);
    }
    mark_dirty();
}

pub fn toggle_control_center() {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.toggle_control_center();
    }
    mark_dirty();
}

pub fn toggle_about() {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.toggle_about();
    }
    mark_dirty();
}

pub fn hide_windows() {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.hide_all_windows();
    }
    mark_dirty();
}

pub fn set_theme(dark: bool) {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.set_theme(dark);
    }
    mark_dirty();
}

pub fn set_wallpaper(style: WallpaperStyle) {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.set_wallpaper(style);
    }
    mark_dirty();
}

pub fn reset_layout() {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.reset_layout();
    }
    mark_dirty();
}

pub fn refresh_files() {
    if !is_active() {
        return;
    }
    if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.refresh_files();
    }
    mark_dirty();
}

pub fn handle_key_if_app_focused(b: u8) -> bool {
    if !is_active() {
        return false;
    }
    let handled = if let Some(desk) = DESKTOP.lock().as_mut() {
        desk.handle_key_if_app_focused(b)
    } else {
        false
    };
    if handled {
        mark_dirty();
    }
    handled
}

pub async fn gui_task() {
    let mut last_refresh_ms = pit::uptime_ms();
    let mut blink = true;

    loop {
        sleep_ms(20).await;

        let now = pit::uptime_ms();
        let periodic = now.saturating_sub(last_refresh_ms) >= 500;
        if periodic {
            last_refresh_ms = now;
            blink = !blink;
        }

        let m = mouse::state();
        let mouse_moved = {
            let mut guard = DESKTOP.lock();
            if let Some(desk) = guard.as_mut() {
                if periodic {
                    desk.set_blink(blink);
                    desk.refresh_files();
                }
                desk.handle_mouse(m)
            } else {
                false
            }
        };

        if periodic || mouse_moved || DIRTY.swap(false, Ordering::AcqRel) {
            let mon = MonitorData::capture();
            if let Some(desk) = DESKTOP.lock().as_mut() {
                desk.render(&mon);
            }
        }
    }
}
