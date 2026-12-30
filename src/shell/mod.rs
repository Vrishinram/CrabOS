pub mod commands;

use alloc::string::String;
use alloc::vec::Vec;

use crate::drivers::console;
use crate::{kprint, kprintln};

const MAX_HISTORY: usize = 16;

fn print_prompt(cwd: &str) {
    kprint!("crabos:{}> ", cwd);
}

fn clear_input_line(len: usize) {
    for _ in 0..len {
        kprint!("\x08 \x08");
    }
}

pub async fn shell_task() {
    let mut cwd = String::from("/");
    let mut line = String::new();
    let mut history: Vec<String> = Vec::new();
    let mut hist_idx: Option<usize> = None;
    let mut esc_state: u8 = 0; // 0 = normal, 1 = got ESC, 2 = got ESC [

    kprintln!();
    print_prompt(&cwd);

    loop {
        let byte = console::read_byte().await;

        // Route typing to focused GUI app (e.g., Notes) before shell
        if crate::gui::handle_key_if_app_focused(byte) {
            continue;
        }

        // Parse ANSI escape sequences (ESC [ A/B) for arrow keys over serial
        if esc_state == 1 {
            if byte == b'[' {
                esc_state = 2;
                continue;
            }
            esc_state = 0;
        } else if esc_state == 2 {
            esc_state = 0;
            match byte {
                b'A' => {
                    handle_history_up(&history, &mut hist_idx, &mut line);
                    continue;
                }
                b'B' => {
                    handle_history_down(&history, &mut hist_idx, &mut line);
                    continue;
                }
                _ => continue,
            }
        }

        match byte {
            0x1B => {
                esc_state = 1;
            }
            console::KEY_UP => {
                handle_history_up(&history, &mut hist_idx, &mut line);
            }
            console::KEY_DOWN => {
                handle_history_down(&history, &mut hist_idx, &mut line);
            }
            console::KEY_LEFT | console::KEY_RIGHT => {}
            console::KEY_F1 => crate::gui::focus_window(0),
            console::KEY_F2 => crate::gui::focus_window(1),
            console::KEY_F3 => crate::gui::focus_window(2),
            console::KEY_F4 => crate::gui::toggle_control_center(),
            0x0C => {
                console::clear_screen();
                print_prompt(&cwd);
                kprint!("{}", line);
            }
            0x03 => {
                kprintln!("^C");
                line.clear();
                hist_idx = None;
                print_prompt(&cwd);
            }
            b'\n' => {
                kprintln!();
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if history.last().map(|s| s.as_str()) != Some(trimmed) {
                        if history.len() >= MAX_HISTORY {
                            history.remove(0);
                        }
                        history.push(String::from(trimmed));
                    }
                    commands::execute(trimmed, &mut cwd);
                }
                line.clear();
                hist_idx = None;
                print_prompt(&cwd);
            }
            0x08 => {
                if line.pop().is_some() {
                    kprint!("\x08 \x08");
                }
            }
            0x20..=0x7E => {
                if line.len() < 240 {
                    line.push(byte as char);
                    console::write_byte(byte);
                }
            }
            _ => {}
        }
    }
}

fn handle_history_up(history: &[String], hist_idx: &mut Option<usize>, line: &mut String) {
    if history.is_empty() {
        return;
    }
    let next = match *hist_idx {
        None => history.len() - 1,
        Some(0) => 0,
        Some(i) => i - 1,
    };
    *hist_idx = Some(next);
    clear_input_line(line.len());
    line.clear();
    line.push_str(&history[next]);
    kprint!("{}", line);
}

fn handle_history_down(history: &[String], hist_idx: &mut Option<usize>, line: &mut String) {
    let Some(curr) = *hist_idx else {
        return;
    };
    clear_input_line(line.len());
    line.clear();
    if curr + 1 < history.len() {
        *hist_idx = Some(curr + 1);
        line.push_str(&history[curr + 1]);
        kprint!("{}", line);
    } else {
        *hist_idx = None;
    }
}
