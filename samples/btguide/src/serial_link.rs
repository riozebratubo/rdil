//! SerialLink: a Classic Bluetooth serial port (RFCOMM, the Serial Port Profile an HC-05
//! speaks), turned into lines of text (DIL's src/serial_link.h/.cpp). Pulse's "Serial" page
//! uses it for a second kind of gadget; docs/BLUETOOTH.md, "Classic RFCOMM".
//!
//! Android only in rdil_bt today: elsewhere connect() fails with "unsupported".

use rdil_bt::{Device, Rfcomm, RfcommOptions, State, StreamEvents};
use rdil_ui::Cx;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

#[derive(Default)]
pub struct SerialEvents {
    /// "connecting", "connected", "closed: ..."
    pub on_state: Option<Box<dyn Fn(&mut Cx, &str)>>,
    /// one line received, without its CR LF
    pub on_line: Option<Box<dyn Fn(&mut Cx, &str)>>,
}

pub struct SerialLink {
    me: Weak<SerialLink>,
    ev: SerialEvents,
    link: RefCell<Option<Rc<dyn Rfcomm>>>,
    /// bytes after the last line end
    pending: RefCell<Vec<u8>>,
}

impl Drop for SerialLink {
    fn drop(&mut self) {
        if let Some(l) = self.link.get_mut().take() {
            l.close(); // quietly: nothing is listening any more
        }
    }
}

impl SerialLink {
    pub fn new(events: SerialEvents) -> Rc<SerialLink> {
        Rc::new_cyclic(|me| SerialLink { me: me.clone(), ev: events, link: RefCell::new(None), pending: RefCell::default() })
    }

    /// The phone's paired devices: an HC-05 has to be paired (PIN 1234 or 0000) before it
    /// shows here, in the system's Bluetooth settings or by a `secure` connect, which pairs
    /// first.
    pub fn paired_devices() -> Vec<Device> {
        rdil_bt::paired()
    }

    pub fn connected(&self) -> bool {
        self.link.borrow().as_ref().is_some_and(|l| l.state() == State::Connected)
    }

    fn state(&self, cx: &mut Cx, s: &str) {
        if let Some(f) = &self.ev.on_state {
            f(cx, s);
        }
    }

    pub fn connect(&self, cx: &mut Cx, address: &str, secure: bool) {
        self.close(cx);
        // the Serial Port Profile's UUID by default; secure pairs first when it has to, an
        // adapter that cannot pair needs false
        let o = RfcommOptions { secure, ..RfcommOptions::default() };
        let (me, me2, me3) = (self.me.clone(), self.me.clone(), self.me.clone());
        // rdil_net::tcp's shape: the same protocol code runs over either
        let ev = StreamEvents {
            on_connected: Some(Box::new(move |cx: &mut Cx| {
                if let Some(s) = me.upgrade() {
                    s.state(cx, "connected");
                }
            })),
            on_data: Some(Box::new(move |cx: &mut Cx, bytes: &[u8]| {
                let Some(s) = me2.upgrade() else { return };
                // A chunk is however much arrived, not a message: split it ourselves.
                s.pending.borrow_mut().extend_from_slice(bytes);
                loop {
                    let line = {
                        let mut p = s.pending.borrow_mut();
                        let Some(nl) = p.iter().position(|&b| b == b'\n') else { break };
                        let mut line: Vec<u8> = p.drain(..=nl).collect();
                        line.pop();
                        if line.last() == Some(&b'\r') {
                            line.pop();
                        }
                        String::from_utf8_lossy(&line).into_owned()
                    };
                    if let Some(f) = &s.ev.on_line {
                        f(cx, &line);
                    }
                }
            })),
            on_closed: Some(Box::new(move |cx: &mut Cx, why: &str| {
                let Some(s) = me3.upgrade() else { return };
                s.link.borrow_mut().take();
                s.state(cx, &if why.is_empty() { "closed by the device".to_string() } else { format!("closed: {why}") });
            })),
        };
        self.pending.borrow_mut().clear();
        let l = rdil_bt::connect_rfcomm(cx, address, o, ev);
        *self.link.borrow_mut() = Some(l);
        self.state(cx, "connecting");
    }

    /// Adds CR LF; false when not connected.
    pub fn send_line(&self, text: &str) -> bool {
        self.link.borrow().as_ref().is_some_and(|l| l.send(format!("{text}\r\n").as_bytes()))
    }

    pub fn close(&self, cx: &mut Cx) {
        let Some(l) = self.link.borrow_mut().take() else { return };
        l.close(); // no callback runs again, so say it ourselves
        self.state(cx, "closed");
    }
}
