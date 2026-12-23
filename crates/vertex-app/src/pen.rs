// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stylus input. GPUI only reports it as mouse input without pressure, so the window
//! messages are read before GPUI gets to see them. Only implemented for Windows so far.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Down,
    Move,
    Up,
}

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub phase: Phase,
    /// Physical pixels, relative to the client area of the window.
    pub position: [f32; 2],
    /// From 0 to 1. `None` if the pen does not measure it.
    pub pressure: Option<f64>,
    /// The pen is used upside down or with the eraser button.
    pub eraser: bool,
}

#[cfg(windows)]
pub use windows_pen::Pen;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_pen {
    use std::cell::Cell;
    use std::rc::Rc;

    use async_channel::Sender;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::Pointer::{
        GetPointerDeviceRects, GetPointerPenInfo, GetPointerPenInfoHistory, GetPointerType,
        POINTER_PEN_INFO,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE, POINTER_INPUT_TYPE, PT_PEN,
        WM_NCDESTROY, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE,
    };

    use super::{Phase, Sample};

    const SUBCLASS_ID: usize = 0x5645_5254;
    const MAX_PRESSURE: f64 = 1024.0;

    /// `[left, top, right, bottom]` in physical pixels of the client area.
    type Area = Rc<Cell<[f32; 4]>>;

    struct State {
        area: Area,
        samples: Sender<Sample>,
        /// The pen that is writing, and its last sample.
        active: Cell<Option<(u32, Sample)>>,
    }

    /// Handle to change the part of the window that is for writing. The rest keeps receiving mouse events.
    pub struct Pen {
        area: Area,
    }

    impl Pen {
        /// Must be called on the thread of the window.
        pub fn attach(window: &impl HasWindowHandle, samples: Sender<Sample>) -> Option<Self> {
            let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            let window = HWND(handle.hwnd.get() as *mut _);
            let area = Area::default();
            let state = Box::new(State {
                area: area.clone(),
                samples,
                active: Cell::new(None),
            });
            let state = Box::into_raw(state);
            // SAFETY: the window is alive and belongs to this thread. The state is freed by WM_NCDESTROY only.
            unsafe {
                if !SetWindowSubclass(window, Some(window_proc), SUBCLASS_ID, state as usize)
                    .as_bool()
                {
                    drop(Box::from_raw(state));
                    return None;
                }
            }
            Some(Self { area })
        }

        pub fn set_area(&self, area: [f32; 4]) {
            self.area.set(area);
        }
    }

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        state: usize,
    ) -> LRESULT {
        let state = state as *mut State;
        // SAFETY: `state` comes from `attach` and stays valid until WM_NCDESTROY, the last message of a window.
        unsafe {
            if message == WM_NCDESTROY {
                let _ = RemoveWindowSubclass(window, Some(window_proc), SUBCLASS_ID);
                drop(Box::from_raw(state));
            } else if (*state).handle(window, message, (wparam.0 & 0xffff) as u32) {
                return LRESULT(0);
            }
            DefSubclassProc(window, message, wparam, lparam)
        }
    }

    impl State {
        /// Returns whether the message was consumed.
        fn handle(&self, window: HWND, message: u32, id: u32) -> bool {
            let active = self.active.get().filter(|(active, _)| *active == id);
            match message {
                WM_POINTERDOWN if self.active.get().is_none() => {
                    let Some(sample) = current(window, id) else {
                        return false;
                    };
                    let ([x, y], [left, top, right, bottom]) = (sample.position, self.area.get());
                    if !(left..right).contains(&x) || !(top..bottom).contains(&y) {
                        return false;
                    }
                    self.send(
                        id,
                        Sample {
                            phase: Phase::Down,
                            ..sample
                        },
                    );
                }
                WM_POINTERUPDATE if active.is_some() => {
                    history(window, id)
                        .into_iter()
                        .for_each(|sample| self.send(id, sample));
                }
                WM_POINTERUP | WM_POINTERCAPTURECHANGED if active.is_some() => {
                    // Pens report no pressure when lifted, so the last sample is the better one.
                    if let Some((_, last)) = self.active.take() {
                        let _ = self.samples.try_send(Sample {
                            phase: Phase::Up,
                            ..last
                        });
                    }
                }
                _ => return false,
            }
            true
        }

        fn send(&self, id: u32, sample: Sample) {
            self.active.set(Some((id, sample)));
            let _ = self.samples.try_send(sample);
        }
    }

    fn current(window: HWND, id: u32) -> Option<Sample> {
        let mut kind = POINTER_INPUT_TYPE::default();
        let mut info = POINTER_PEN_INFO::default();
        // SAFETY: plain out parameters.
        unsafe {
            GetPointerType(id, &mut kind).ok()?;
            if kind != PT_PEN {
                return None;
            }
            GetPointerPenInfo(id, &mut info).ok()?;
        }
        Some(sample(window, &info))
    }

    /// All samples since the last message, oldest first.
    fn history(window: HWND, id: u32) -> Vec<Sample> {
        let mut count = 0;
        // SAFETY: the buffer has room for `count` entries, and Windows writes no more than that.
        let mut infos = unsafe {
            if GetPointerPenInfoHistory(id, &mut count, None).is_err() {
                return vec![];
            }
            let mut infos = vec![POINTER_PEN_INFO::default(); count as usize];
            if GetPointerPenInfoHistory(id, &mut count, Some(infos.as_mut_ptr())).is_err() {
                return vec![];
            }
            infos
        };
        infos.truncate(count as usize);
        infos
            .iter()
            .rev()
            .map(|info| sample(window, info))
            .collect()
    }

    fn sample(window: HWND, info: &POINTER_PEN_INFO) -> Sample {
        let mut origin = POINT::default();
        // SAFETY: plain in/out parameter.
        let _ = unsafe { ScreenToClient(window, &mut origin) };
        let [x, y] = screen_position(info);
        Sample {
            phase: Phase::Move,
            position: [x + origin.x as f32, y + origin.y as f32],
            pressure: (info.penMask & PEN_MASK_PRESSURE != 0)
                .then(|| f64::from(info.pressure) / MAX_PRESSURE),
            eraser: info.penFlags & (PEN_FLAG_INVERTED | PEN_FLAG_ERASER) != 0,
        }
    }

    /// Pens are far more precise than the screen, which matters for small handwriting.
    fn screen_position(info: &POINTER_PEN_INFO) -> [f32; 2] {
        let pixel = info.pointerInfo.ptPixelLocation;
        let rounded = [pixel.x as f32, pixel.y as f32];
        let (mut device, mut display) = (RECT::default(), RECT::default());
        // SAFETY: plain out parameters.
        if unsafe {
            GetPointerDeviceRects(info.pointerInfo.sourceDevice, &mut device, &mut display)
        }
        .is_err()
        {
            return rounded;
        }
        let map = |value: i32, from: (i32, i32), to: (i32, i32)| {
            let ratio = f64::from(value - from.0) / f64::from((from.1 - from.0).max(1));
            (f64::from(to.0) + ratio * f64::from(to.1 - to.0)) as f32
        };
        let precise = info.pointerInfo.ptHimetricLocation;
        let precise = [
            map(
                precise.x,
                (device.left, device.right),
                (display.left, display.right),
            ),
            map(
                precise.y,
                (device.top, device.bottom),
                (display.top, display.bottom),
            ),
        ];
        // Some drivers report nonsense here.
        let plausible = (0..2).all(|i| (precise[i] - rounded[i]).abs() <= 2.0);
        if plausible { precise } else { rounded }
    }
}
