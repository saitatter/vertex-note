// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pens and fingers. GPUI only reports them as mouse input without pressure, so the window messages are read before
//! GPUI gets to see them. Only for Windows, see [`crate::stylus`] for the others.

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

#[derive(Clone, Copy, Debug)]
pub struct Finger {
    pub id: u32,
    pub phase: Phase,
    /// Physical pixels, relative to the client area of the window.
    pub position: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Pen(Sample),
    Finger(Finger),
    /// A pen came close, so the fingers belong to a hand that rests on the screen.
    Palm,
}

#[cfg(windows)]
pub use windows_pen::Pen;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_pen {
    use std::cell::{Cell, RefCell};
    use std::collections::HashSet;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use async_channel::Sender;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::Input::Pointer::{
        GetPointerDeviceRects, GetPointerInfo, GetPointerPenInfo, GetPointerPenInfoHistory,
        GetPointerType, POINTER_INFO, POINTER_PEN_INFO,
    };
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE, POINTER_INPUT_TYPE, PT_PEN,
        PT_TOUCH, WM_NCDESTROY, WM_POINTERCAPTURECHANGED, WM_POINTERDOWN, WM_POINTERUP,
        WM_POINTERUPDATE,
    };

    use super::{Finger, Input, Phase, Sample};

    const SUBCLASS_ID: usize = 0x5645_5254;
    const MAX_PRESSURE: f64 = 1024.0;
    /// Fingers are ignored for this long after a pen was close to the screen.
    const PALM: Duration = Duration::from_millis(500);

    /// `[left, top, right, bottom]` in physical pixels of the client area.
    type Area = Rc<Cell<[f32; 4]>>;

    struct State {
        area: Area,
        inputs: Sender<Input>,
        /// The pen that is writing, and its last sample.
        active: Cell<Option<(u32, Sample)>>,
        /// When a pen was close to the screen for the last time.
        seen: Cell<Option<Instant>>,
        /// Fingers that touch the area, and whether they are taken for a palm.
        fingers: RefCell<HashSet<u32>>,
        palms: RefCell<HashSet<u32>>,
        touch: Rc<Cell<bool>>,
    }

    /// Handle to change the part of the window that is for writing. The rest keeps receiving mouse events.
    pub struct Pen {
        area: Area,
        touch: Rc<Cell<bool>>,
    }

    impl Pen {
        /// Must be called on the thread of the window.
        pub fn attach(window: &impl HasWindowHandle, inputs: Sender<Input>) -> Option<Self> {
            let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            let window = HWND(handle.hwnd.get() as *mut _);
            let area = Area::default();
            let touch = Rc::new(Cell::new(true));
            let state = Box::new(State {
                area: area.clone(),
                inputs,
                active: Cell::new(None),
                seen: Cell::new(None),
                fingers: RefCell::default(),
                palms: RefCell::default(),
                touch: touch.clone(),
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
            Some(Self { area, touch })
        }

        pub fn set_area(&self, area: [f32; 4]) {
            self.area.set(area);
        }

        /// Whether fingers are reported. Otherwise, they act like a mouse.
        pub fn set_touch(&self, touch: bool) {
            self.touch.set(touch);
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
            if active.is_none() && matches!(message, WM_POINTERDOWN | WM_POINTERUPDATE) {
                match kind(id) {
                    Some(PT_PEN) => self.pen_is_close(),
                    Some(PT_TOUCH) => return self.finger(window, message, id),
                    _ => {}
                }
            } else if self.is_finger(id) {
                return self.finger(window, message, id);
            }
            match message {
                WM_POINTERDOWN if self.active.get().is_none() => {
                    let Some(sample) = current(window, id) else {
                        return false;
                    };
                    if !self.contains(sample.position) {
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
                        self.seen.set(Some(Instant::now()));
                        let _ = self.inputs.try_send(Input::Pen(Sample {
                            phase: Phase::Up,
                            ..last
                        }));
                    }
                }
                _ => return false,
            }
            true
        }

        fn send(&self, id: u32, sample: Sample) {
            self.active.set(Some((id, sample)));
            let _ = self.inputs.try_send(Input::Pen(sample));
        }

        fn contains(&self, [x, y]: [f32; 2]) -> bool {
            let [left, top, right, bottom] = self.area.get();
            (left..right).contains(&x) && (top..bottom).contains(&y)
        }

        fn is_finger(&self, id: u32) -> bool {
            self.fingers.borrow().contains(&id) || self.palms.borrow().contains(&id)
        }

        fn pen_is_close(&self) {
            self.seen.set(Some(Instant::now()));
            let mut fingers = self.fingers.borrow_mut();
            if !fingers.is_empty() {
                self.palms.borrow_mut().extend(fingers.drain());
                let _ = self.inputs.try_send(Input::Palm);
            }
        }

        fn finger(&self, window: HWND, message: u32, id: u32) -> bool {
            let phase = match message {
                WM_POINTERDOWN => Phase::Down,
                WM_POINTERUPDATE => Phase::Move,
                WM_POINTERUP | WM_POINTERCAPTURECHANGED => Phase::Up,
                _ => return false,
            };
            let position = position(window, id);
            if phase == Phase::Down {
                if !position.is_some_and(|position| self.contains(position)) {
                    return false;
                }
                let writing = self.active.get().is_some();
                let palm = self.seen.get().is_some_and(|seen| seen.elapsed() < PALM);
                if writing || palm {
                    self.palms.borrow_mut().insert(id);
                } else if self.touch.get() {
                    self.fingers.borrow_mut().insert(id);
                } else {
                    return false;
                }
            }
            if self.palms.borrow().contains(&id) {
                if phase == Phase::Up {
                    self.palms.borrow_mut().remove(&id);
                }
                return true;
            }
            if !self.fingers.borrow().contains(&id) {
                return false;
            }
            if phase == Phase::Up {
                self.fingers.borrow_mut().remove(&id);
            }
            let position = position.unwrap_or_default();
            let finger = Finger {
                id,
                phase,
                position,
            };
            let _ = self.inputs.try_send(Input::Finger(finger));
            true
        }
    }

    fn kind(id: u32) -> Option<POINTER_INPUT_TYPE> {
        let mut kind = POINTER_INPUT_TYPE::default();
        // SAFETY: plain out parameter.
        unsafe { GetPointerType(id, &mut kind) }.ok()?;
        Some(kind)
    }

    fn position(window: HWND, id: u32) -> Option<[f32; 2]> {
        let mut info = POINTER_INFO::default();
        // SAFETY: plain out parameter, and in/out parameter.
        unsafe {
            GetPointerInfo(id, &mut info).ok()?;
            ScreenToClient(window, &mut info.ptPixelLocation)
                .ok()
                .ok()?;
        }
        Some([info.ptPixelLocation.x as f32, info.ptPixelLocation.y as f32])
    }

    fn current(window: HWND, id: u32) -> Option<Sample> {
        if kind(id) != Some(PT_PEN) {
            return None;
        }
        let mut info = POINTER_PEN_INFO::default();
        // SAFETY: plain out parameter.
        unsafe { GetPointerPenInfo(id, &mut info) }.ok()?;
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
