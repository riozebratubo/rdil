//! What the network is doing, on Windows (DIL's dil_net_status_win32.cpp): the Network
//! List Manager for whether there is internet and what it costs, the route to the outside
//! for what kind of interface it leaves by, and iphlpapi's change notifications for when
//! to ask again.

use crate::com::{slot, Com, Guid, Hresult, Obj, SLOT_QUERY};
use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::Mutex;

const CLSID_NETWORK_LIST_MANAGER: Guid = Guid(0xDCB0_0C01, 0x570F, 0x4A9B, [0x8D, 0x69, 0x19, 0x9F, 0xDB, 0xA5, 0x72, 0x3B]);
const IID_INETWORK_LIST_MANAGER: Guid = Guid(0xDCB0_0000, 0x570F, 0x4A9B, [0x8D, 0x69, 0x19, 0x9F, 0xDB, 0xA5, 0x72, 0x3B]);
const IID_INETWORK_COST_MANAGER: Guid = Guid(0xDCB0_0008, 0x570F, 0x4A9B, [0x8D, 0x69, 0x19, 0x9F, 0xDB, 0xA5, 0x72, 0x3B]);
/// INetworkListManager (IDispatch + 6): GetConnectivity
const NLM_GET_CONNECTIVITY: usize = 13;
/// INetworkCostManager (IUnknown + 0): GetCost
const COST_GET_COST: usize = 3;
const NLM_CONNECTIVITY_IPV4_INTERNET: u32 = 0x40;
const NLM_CONNECTIVITY_IPV6_INTERNET: u32 = 0x400;
const COST_PAID: u32 = 0x2 | 0x4 | 0x10000 | 0x20000 | 0x40000;
const COINIT_MULTITHREADED: u32 = 0;

/// What kind of interface traffic to the outside leaves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Unknown,
    Wifi,
    Ethernet,
    Cellular,
    Vpn,
    Other,
}

/// The network now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub online: bool,
    pub metered: bool,
    /// None when offline
    pub kind: Option<Kind>,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> Hresult;
    fn CoUninitialize();
}

#[repr(C)]
struct SockaddrIn {
    family: u16,
    port: u16,
    addr: u32,
    zero: [u8; 8],
}

/// IP_ADAPTER_ADDRESSES' head, as far as IfType and Ipv6IfIndex.
#[repr(C)]
struct AdapterAddresses {
    length: u32,
    if_index: u32,
    next: *const AdapterAddresses,
    adapter_name: *const u8,
    unicast: *const c_void,
    anycast: *const c_void,
    multicast: *const c_void,
    dns: *const c_void,
    dns_suffix: *const u16,
    description: *const u16,
    friendly_name: *const u16,
    physical: [u8; 8],
    physical_len: u32,
    flags: u32,
    mtu: u32,
    if_type: u32,
    oper_status: i32,
    ipv6_if_index: u32,
}

type InterfaceCb = unsafe extern "system" fn(*mut c_void, *mut c_void, i32);

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetBestInterfaceEx(dest: *const SockaddrIn, index: *mut u32) -> u32;
    fn GetAdaptersAddresses(family: u32, flags: u32, reserved: *mut c_void, out: *mut c_void, size: *mut u32) -> u32;
    fn NotifyIpInterfaceChange(family: u16, cb: InterfaceCb, ctx: *mut c_void, initial: u8, handle: *mut *mut c_void) -> u32;
    fn NotifyRouteChange2(family: u16, cb: InterfaceCb, ctx: *mut c_void, initial: u8, handle: *mut *mut c_void) -> u32;
    fn CancelMibChangeNotify2(handle: *mut c_void) -> u32;
}

const AF_UNSPEC: u16 = 0;
const AF_INET: u16 = 2;
const ERROR_BUFFER_OVERFLOW: u32 = 111;

fn route_kind() -> Kind {
    let dest = SockaddrIn { family: AF_INET, port: 0, addr: 0x0808_0808u32.to_be(), zero: [0; 8] };
    let mut index = 0u32;
    // SAFETY: a route lookup into a DWORD.
    if unsafe { GetBestInterfaceEx(&dest, &mut index) } != 0 || index == 0 {
        return Kind::Unknown;
    }
    let flags = 0x1 | 0x2 | 0x4 | 0x8 | 0x20;
    let mut size = 16 * 1024u32;
    let mut mem: Vec<u64> = vec![0; size as usize / 8];
    // SAFETY: `mem` holds `size` bytes, 8-aligned.
    let mut rc = unsafe { GetAdaptersAddresses(0, flags, null_mut(), mem.as_mut_ptr() as *mut c_void, &mut size) };
    if rc == ERROR_BUFFER_OVERFLOW {
        mem = vec![0; (size as usize).div_ceil(8)];
        // SAFETY: as above, at the size it asked for.
        rc = unsafe { GetAdaptersAddresses(0, flags, null_mut(), mem.as_mut_ptr() as *mut c_void, &mut size) };
    }
    if rc != 0 {
        return Kind::Unknown;
    }
    let mut a = mem.as_ptr() as *const AdapterAddresses;
    while !a.is_null() {
        // SAFETY: a list GetAdaptersAddresses wrote into `mem`, alive here.
        let ad = unsafe { &*a };
        if ad.if_index == index || ad.ipv6_if_index == index {
            return match ad.if_type {
                71 => Kind::Wifi,
                6 => Kind::Ethernet,
                243 | 244 => Kind::Cellular,
                131 | 23 => Kind::Vpn,
                _ => Kind::Other,
            };
        }
        a = ad.next;
    }
    Kind::Unknown
}

/// The network now; None when the platform could not be asked.
pub fn now() -> Option<Now> {
    // SAFETY: a plain call; balanced below when it succeeded.
    let ours = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) } >= 0;
    let r = (|| {
        let nlm = Com::create(&CLSID_NETWORK_LIST_MANAGER, &IID_INETWORK_LIST_MANAGER, false).ok()?;
        let mut conn = 0u32;
        // SAFETY: INetworkListManager::GetConnectivity(NLM_CONNECTIVITY*).
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32) -> Hresult>(nlm.0, NLM_GET_CONNECTIVITY)(nlm.0, &mut conn) };
        if hr < 0 {
            return None;
        }
        let online = conn & (NLM_CONNECTIVITY_IPV4_INTERNET | NLM_CONNECTIVITY_IPV6_INTERNET) != 0;
        let mut metered = false;
        let mut cost: Obj = null_mut();
        // SAFETY: IUnknown::QueryInterface writes one reference or nothing.
        let hr = unsafe { slot::<unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hresult>(nlm.0, SLOT_QUERY)(nlm.0, &IID_INETWORK_COST_MANAGER, &mut cost) };
        if let Ok(cost) = Com::made(hr, cost) {
            let mut v = 0u32;
            // SAFETY: INetworkCostManager::GetCost(DWORD*, NLM_SOCKADDR* = null).
            if unsafe { slot::<unsafe extern "system" fn(Obj, *mut u32, *const c_void) -> Hresult>(cost.0, COST_GET_COST)(cost.0, &mut v, core::ptr::null()) } >= 0 {
                metered = v & COST_PAID != 0;
            }
        }
        Some(Now { online, metered, kind: online.then(route_kind) })
    })();
    if ours {
        // SAFETY: balances the successful CoInitializeEx.
        unsafe { CoUninitialize() };
    }
    r
}

struct Watch {
    changed: Option<fn()>,
    interfaces: usize,
    routes: usize,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch { changed: None, interfaces: 0, routes: 0 });
static CHANGED: Mutex<Option<fn()>> = Mutex::new(None);

unsafe extern "system" fn on_change(_: *mut c_void, _: *mut c_void, _: i32) {
    let f = *CHANGED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(f) = f {
        f();
    }
}

/// Calls `changed` (from a thread-pool thread) when an interface or the default route
/// moves.
pub fn watch(changed: fn()) {
    let mut w = WATCH.lock().unwrap_or_else(|p| p.into_inner());
    if w.changed.is_some() {
        return;
    }
    w.changed = Some(changed);
    *CHANGED.lock().unwrap_or_else(|p| p.into_inner()) = Some(changed);
    let (mut a, mut b) = (null_mut(), null_mut());
    // SAFETY: registrations whose callback is a plain function; handles out.
    unsafe {
        if NotifyIpInterfaceChange(AF_UNSPEC, on_change, null_mut(), 0, &mut a) != 0 {
            a = null_mut();
        }
        if NotifyRouteChange2(AF_UNSPEC, on_change, null_mut(), 0, &mut b) != 0 {
            b = null_mut();
        }
    }
    w.interfaces = a as usize;
    w.routes = b as usize;
}

/// Stops; no `changed` runs after this returns.
pub fn unwatch() {
    let mut w = WATCH.lock().unwrap_or_else(|p| p.into_inner());
    if w.changed.is_none() {
        return;
    }
    // SAFETY: handles from the registrations above; CancelMibChangeNotify2 waits for
    // callbacks in flight.
    unsafe {
        if w.interfaces != 0 {
            CancelMibChangeNotify2(w.interfaces as *mut c_void);
        }
        if w.routes != 0 {
            CancelMibChangeNotify2(w.routes as *mut c_void);
        }
    }
    w.interfaces = 0;
    w.routes = 0;
    w.changed = None;
    *CHANGED.lock().unwrap_or_else(|p| p.into_inner()) = None;
}
