// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pressure of pens with X11 and on macOS. GPUI reports pens as a mouse there, so what it leaves out is read on the
//! side, and belongs to the mouse event that is handled next. Windows has [`crate::pen`] instead.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const KNOWN: u64 = 1 << 63;
const ERASER: u64 = 1 << 62;
/// A pen that writes is never without pressure, but the event that says so may come late.
const LEAST: f64 = 0.05;

/// The state of the pen, which is written and read by different threads.
#[derive(Clone, Default)]
struct Latest(Arc<AtomicU64>);

impl Latest {
    fn set(&self, pressure: f64, eraser: bool) {
        let bits = u64::from((pressure as f32).to_bits());
        let bits = bits | KNOWN | if eraser { ERASER } else { 0 };
        self.0.store(bits, Ordering::Relaxed);
    }

    /// Something else than a pen was used.
    fn clear(&self) {
        self.0.store(0, Ordering::Relaxed);
    }

    fn get(&self) -> (Option<f64>, bool) {
        let bits = self.0.load(Ordering::Relaxed);
        let pressure = f64::from(f32::from_bits(bits as u32)).clamp(LEAST, 1.0);
        ((bits & KNOWN != 0).then_some(pressure), bits & ERASER != 0)
    }
}

#[cfg(not(windows))]
pub struct Stylus {
    latest: Latest,
    #[cfg(target_os = "macos")]
    _monitor: mac::Monitor,
}

#[cfg(not(windows))]
impl Stylus {
    /// The pressure from 0 to 1 if a pen is used, and whether it erases.
    pub fn read(&self) -> (Option<f64>, bool) {
        self.latest.get()
    }

    #[cfg(target_os = "linux")]
    pub fn attach(window: &impl raw_window_handle::HasWindowHandle) -> Option<Self> {
        use raw_window_handle::RawWindowHandle::{Xcb, Xlib};
        // There is nothing to see for windows of Wayland.
        if !matches!(window.window_handle().ok()?.as_raw(), Xcb(_) | Xlib(_)) {
            return None;
        }
        let latest = Latest::default();
        let own = latest.clone();
        let listen = move || {
            // Without the extension, pens write like a mouse.
            let _ = x11::listen(&own);
            own.clear();
        };
        let thread = std::thread::Builder::new().name("pen".into());
        thread.spawn(listen).ok()?;
        Some(Self { latest })
    }

    /// Must be called on the main thread.
    #[cfg(target_os = "macos")]
    pub fn attach<W>(_: &W) -> Option<Self> {
        let latest = Latest::default();
        let _monitor = mac::Monitor::start(latest.clone())?;
        Some(Self { latest, _monitor })
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    pub fn attach<W>(_: &W) -> Option<Self> {
        None
    }
}

/// Events only have the values that changed. Bits of the mask say which.
#[cfg(any(test, target_os = "linux"))]
fn position_of(axis: u16, mask: &[u32]) -> Option<usize> {
    let (word, bit) = (usize::from(axis / 32), u32::from(axis % 32));
    let own = *mask.get(word)?;
    if own & (1 << bit) == 0 {
        return None;
    }
    let before: u32 = mask[..word].iter().map(|word| word.count_ones()).sum();
    Some((before + (own & ((1 << bit) - 1)).count_ones()) as usize)
}

#[cfg(target_os = "linux")]
mod x11 {
    use std::collections::HashMap;

    use x11rb::connection::Connection;
    use x11rb::errors::ReplyOrIdError;
    use x11rb::protocol::Event;
    use x11rb::protocol::xinput::{
        ConnectionExt as _, Device, DeviceClassData, EventMask, Fp3232, XIEventMask,
    };
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;

    use super::{Latest, position_of};

    struct Axis {
        number: u16,
        min: f64,
        max: f64,
        eraser: bool,
        /// From 0 to 1.
        pressure: f64,
    }

    fn number(value: Fp3232) -> f64 {
        f64::from(value.integral) + f64::from(value.frac) / 2f64.powi(32)
    }

    /// Devices that measure pressure.
    fn pens(connection: &RustConnection, label: u32) -> Result<HashMap<u16, Axis>, ReplyOrIdError> {
        let devices = connection.xinput_xi_query_device(Device::ALL)?.reply()?;
        let pens = devices.infos.iter().filter_map(|device| {
            let axis = device.classes.iter().find_map(|class| match &class.data {
                DeviceClassData::Valuator(axis) if axis.label == label => Some(axis),
                _ => None,
            })?;
            let (min, max) = (number(axis.min), number(axis.max));
            // The drivers have a device for each end of the pen.
            let name = String::from_utf8_lossy(&device.name).to_lowercase();
            let axis = Axis {
                number: axis.number,
                min,
                max,
                eraser: name.contains("eraser"),
                pressure: 0.0,
            };
            (max > min).then_some((device.deviceid, axis))
        });
        Ok(pens.collect())
    }

    /// Only ends if something is wrong.
    pub fn listen(latest: &Latest) -> Result<(), ReplyOrIdError> {
        let connected = RustConnection::connect(None);
        let Ok((connection, screen)) = connected else {
            return Ok(());
        };
        let root = connection.setup().roots[screen].root;
        connection.xinput_xi_query_version(2, 2)?.reply()?;
        let label = connection
            .intern_atom(false, b"Abs Pressure")?
            .reply()?
            .atom;
        let masks = [
            EventMask {
                deviceid: Device::ALL_MASTER.into(),
                mask: vec![XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_PRESS],
            },
            EventMask {
                deviceid: Device::ALL.into(),
                mask: vec![XIEventMask::HIERARCHY],
            },
        ];
        connection.xinput_xi_select_events(root, &masks)?.check()?;
        let mut pens = pens(&connection, label)?;
        loop {
            match connection.wait_for_event()? {
                Event::XinputRawMotion(event) | Event::XinputRawButtonPress(event) => {
                    let Some(axis) = pens.get_mut(&event.sourceid) else {
                        latest.clear();
                        continue;
                    };
                    let index = position_of(axis.number, &event.valuator_mask);
                    if let Some(value) = index.and_then(|index| event.axisvalues.get(index)) {
                        axis.pressure = (number(*value) - axis.min) / (axis.max - axis.min);
                    }
                    latest.set(axis.pressure, axis.eraser);
                }
                Event::XinputHierarchy(_) => pens = self::pens(&connection, label)?,
                _ => {}
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::cell::Cell;
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventSubtype, NSEventType, NSPointingDeviceType};

    use super::Latest;

    /// Sees the events of the application before its windows do.
    pub struct Monitor(Retained<AnyObject>);

    impl Monitor {
        pub fn start(latest: Latest) -> Option<Self> {
            let eraser = Cell::new(false);
            let watch = move |event: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: the event is valid while the monitor is called.
                let known = unsafe { event.as_ref() };
                let kind = known.r#type();
                // Only these kinds of the mask have a subtype.
                let subtype = match kind {
                    NSEventType::TabletPoint => NSEventSubtype::TabletPoint,
                    NSEventType::TabletProximity => NSEventSubtype::TabletProximity,
                    _ => known.subtype(),
                };
                match subtype {
                    NSEventSubtype::TabletPoint => {
                        latest.set(f64::from(known.pressure()), eraser.get());
                    }
                    NSEventSubtype::TabletProximity => {
                        eraser.set(known.pointingDeviceType() == NSPointingDeviceType::Eraser);
                    }
                    _ => latest.clear(),
                }
                event.as_ptr()
            };
            let mask = NSEventMask::LeftMouseDown
                | NSEventMask::LeftMouseDragged
                | NSEventMask::LeftMouseUp
                | NSEventMask::MouseMoved
                | NSEventMask::TabletPoint
                | NSEventMask::TabletProximity;
            // SAFETY: the block returns the event it was given, and AppKit keeps a copy of the block.
            let monitor = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &RcBlock::new(watch))
            };
            monitor.map(Self)
        }
    }

    impl Drop for Monitor {
        fn drop(&mut self) {
            // SAFETY: the object comes from the function that adds monitors, and is only removed here.
            unsafe { NSEvent::removeMonitor(&self.0) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LEAST, Latest, position_of};

    #[test]
    fn the_state_is_shared() {
        let latest = Latest::default();
        let reader = latest.clone();
        assert_eq!(reader.get(), (None, false));
        latest.set(0.5, true);
        assert_eq!(reader.get(), (Some(0.5), true));
        latest.set(0.0, false);
        assert_eq!(reader.get(), (Some(LEAST), false));
        latest.set(7.0, false);
        assert_eq!(reader.get(), (Some(1.0), false));
        latest.clear();
        assert_eq!(reader.get(), (None, false));
    }

    #[test]
    fn values_are_found_by_their_bits() {
        assert_eq!(position_of(2, &[0b111]), Some(2));
        assert_eq!(position_of(2, &[0b100]), Some(0));
        assert_eq!(position_of(2, &[0b011]), None);
        assert_eq!(position_of(33, &[0b101, 0b10]), Some(2));
        assert_eq!(position_of(40, &[0b111]), None);
    }
}
