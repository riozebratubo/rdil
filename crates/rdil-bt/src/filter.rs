//! Which adverts a scan hands on (DIL's dil_bt_filter.h; ScanOptions::every_advert). Kept
//! by each backend beside its scan and asked on whatever thread the platform reports
//! adverts on, before the advert is posted to the frame thread: an advert that says
//! nothing new costs no frame.

use crate::Advert;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub struct AdvertFilter {
    every: bool,
    seen: Mutex<HashMap<String, Advert>>,
}

impl AdvertFilter {
    pub fn new(every: bool) -> AdvertFilter {
        AdvertFilter { every, seen: Mutex::new(HashMap::new()) }
    }

    /// Whether `a` is the first heard from its address, or says something those before it
    /// did not. The signal strength is left out. What `a` leaves out is filled in from
    /// those before it (an active scan hears the advert and the scan response apart).
    pub fn pass(&self, a: &mut Advert) -> bool {
        if self.every {
            return true;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let Some(was) = seen.get_mut(&a.address) else {
            seen.insert(a.address.clone(), a.clone());
            return true;
        };
        if a.name.is_empty() {
            a.name = was.name.clone();
        }
        if a.services.is_empty() {
            a.services = was.services.clone();
        }
        if a.manufacturer_id < 0 {
            a.manufacturer_id = was.manufacturer_id;
            a.manufacturer_data = was.manufacturer_data.clone();
        }
        a.connectable = a.connectable || was.connectable;
        // The rule: manufacturer data is updated in place, not news (phones and earbuds
        // turn theirs over all the time). Kept, so the next advert handed on carries it.
        let news = a.name != was.name || a.services != was.services || a.connectable != was.connectable;
        if news {
            *was = a.clone();
        } else {
            was.manufacturer_id = a.manufacturer_id;
            was.manufacturer_data = a.manufacturer_data.clone();
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ad(addr: &str, name: &str, services: &[&str], mid: i32) -> Advert {
        Advert { address: addr.into(), name: name.into(), services: services.iter().map(|s| s.to_string()).collect(), manufacturer_id: mid, ..Default::default() }
    }

    #[test]
    fn news_only() {
        let f = AdvertFilter::new(false);
        assert!(f.pass(&mut ad("A", "strap", &[], -1)));
        // the same again, a new signal strength: not news
        let mut a = ad("A", "strap", &[], -1);
        a.rssi = -30;
        assert!(!f.pass(&mut a));
        // the scan response: services, the name left out and filled in
        let mut r = ad("A", "", &["180d"], -1);
        assert!(f.pass(&mut r));
        assert_eq!(r.name, "strap");
        // manufacturer data alone: updated in place, not news; carried on later
        assert!(!f.pass(&mut ad("A", "", &[], 76)));
        let mut n = ad("A", "strap 2", &[], -1);
        assert!(f.pass(&mut n));
        assert_eq!(n.manufacturer_id, 76);
        assert_eq!(n.services, vec!["180d".to_string()]);
        // another address is its own
        assert!(f.pass(&mut ad("B", "", &[], -1)));
        // every advert
        let all = AdvertFilter::new(true);
        assert!(all.pass(&mut ad("A", "", &[], -1)) && all.pass(&mut ad("A", "", &[], -1)));
    }
}
