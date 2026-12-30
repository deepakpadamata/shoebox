//! The holdings of a [`crate::library_state::LibraryState`], packed (M4-11e step 1).
//!
//! A library has a few holdings per blob and a handful of devices, so holdings are kept in one
//! map by blob, each blob's holders in an exact-size slice sorted by device. A holder keeps small
//! indexes into a device table instead of 32-byte ids. Holdings go in and come out as plain
//! `Lww<Option<BlobKind>>` registers; "no longer held" (`None`) is kept, so later merges still
//! order against it.

use crate::hlc::Hlc;
use crate::ids::{Blake3Hash, EndpointId};
use crate::merge::Lww;
use crate::model::BlobKind;
use std::collections::{BTreeMap, HashMap};

const NOT_HELD: u8 = u8::MAX;

fn kind_byte(kind: Option<BlobKind>) -> u8 {
    match kind {
        None => NOT_HELD,
        Some(BlobKind::Original) => 0,
        Some(BlobKind::Preview) => 1,
        Some(BlobKind::Thumb) => 2,
        Some(BlobKind::Index) => 3,
        Some(BlobKind::Motion) => 4,
    }
}

fn byte_kind(b: u8) -> Option<BlobKind> {
    match b {
        0 => Some(BlobKind::Original),
        1 => Some(BlobKind::Preview),
        2 => Some(BlobKind::Thumb),
        3 => Some(BlobKind::Index),
        4 => Some(BlobKind::Motion),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Holder {
    physical_ms: u64,
    counter: u32,
    /// Index into the device table.
    device: u32,
    /// The device of the HLC: the holder itself for every record a device writes, but kept so a
    /// register comes out exactly as it went in.
    clock_device: u32,
    kind: u8,
}

#[derive(Clone, Default)]
pub(crate) struct HoldingsTable {
    devices: Vec<EndpointId>,
    index: HashMap<EndpointId, u32>,
    by_blob: BTreeMap<Blake3Hash, Box<[Holder]>>,
}

impl HoldingsTable {
    fn device_index(&mut self, d: &EndpointId) -> u32 {
        if let Some(i) = self.index.get(d) {
            return *i;
        }
        let i = self.devices.len() as u32;
        self.devices.push(*d);
        self.index.insert(*d, i);
        i
    }

    fn unpack(&self, h: &Holder) -> (EndpointId, Lww<Option<BlobKind>>) {
        (
            self.devices[h.device as usize],
            Lww {
                value: byte_kind(h.kind),
                hlc: Hlc {
                    physical_ms: h.physical_ms,
                    counter: h.counter,
                    device: self.devices[h.clock_device as usize],
                },
            },
        )
    }

    /// Position of `device` among `holders` (sorted by device id).
    fn find(&self, holders: &[Holder], device: &EndpointId) -> Result<usize, usize> {
        holders.binary_search_by(|h| self.devices[h.device as usize].cmp(device))
    }

    /// The register for `(device, blob)`, if anything was ever recorded.
    pub(crate) fn get(
        &self,
        device: &EndpointId,
        blob: &Blake3Hash,
    ) -> Option<Lww<Option<BlobKind>>> {
        let holders = self.by_blob.get(blob)?;
        let at = self.find(holders, device).ok()?;
        Some(self.unpack(&holders[at]).1)
    }

    /// Set the register for `(device, blob)`.
    pub(crate) fn insert(
        &mut self,
        device: &EndpointId,
        blob: &Blake3Hash,
        value: &Lww<Option<BlobKind>>,
    ) {
        let holder = Holder {
            physical_ms: value.hlc.physical_ms,
            counter: value.hlc.counter,
            device: self.device_index(device),
            clock_device: self.device_index(&value.hlc.device),
            kind: kind_byte(value.value),
        };
        let pos = match self.by_blob.get(blob) {
            Some(holders) => self.find(holders, device),
            None => Err(0),
        };
        let holders = self.by_blob.entry(*blob).or_default();
        match pos {
            Ok(at) => holders[at] = holder,
            Err(at) => {
                let mut v = std::mem::take(holders).into_vec();
                v.insert(at, holder);
                *holders = v.into_boxed_slice();
            }
        }
    }

    /// Every register recorded for `blob`, held or not, in device order.
    pub(crate) fn of_blob(
        &self,
        blob: &Blake3Hash,
    ) -> impl Iterator<Item = (EndpointId, Lww<Option<BlobKind>>)> + '_ {
        self.by_blob
            .get(blob)
            .into_iter()
            .flat_map(|holders| holders.iter().map(|h| self.unpack(h)))
    }

    /// Every register, in `(device, blob)` order.
    pub(crate) fn all(&self) -> Vec<(EndpointId, Blake3Hash, Lww<Option<BlobKind>>)> {
        let mut out: Vec<_> = self
            .by_blob
            .iter()
            .flat_map(|(blob, holders)| {
                holders.iter().map(move |h| {
                    let (device, lww) = self.unpack(h);
                    (device, *blob, lww)
                })
            })
            .collect();
        out.sort_by_key(|(device, blob, _)| (*device, *blob));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(n: u8) -> EndpointId {
        EndpointId([n; 32])
    }

    fn blob(n: u8) -> Blake3Hash {
        Blake3Hash([n; 32])
    }

    fn reg(kind: Option<BlobKind>, ms: u64, clock: u8) -> Lww<Option<BlobKind>> {
        Lww {
            value: kind,
            hlc: Hlc {
                physical_ms: ms,
                counter: 7,
                device: dev(clock),
            },
        }
    }

    #[test]
    fn a_register_comes_out_as_it_went_in() {
        let mut t = HoldingsTable::default();
        for kind in [
            None,
            Some(BlobKind::Original),
            Some(BlobKind::Preview),
            Some(BlobKind::Thumb),
            Some(BlobKind::Index),
            Some(BlobKind::Motion),
        ] {
            // A clock device other than the holder is kept too.
            let r = reg(kind, 42, 9);
            t.insert(&dev(1), &blob(1), &r);
            assert_eq!(t.get(&dev(1), &blob(1)), Some(r));
        }
        assert_eq!(t.get(&dev(2), &blob(1)), None);
        assert_eq!(t.get(&dev(1), &blob(2)), None);
    }

    #[test]
    fn holders_are_in_device_order_whatever_order_they_arrive_in() {
        let mut t = HoldingsTable::default();
        for d in [3, 1, 2] {
            t.insert(
                &dev(d),
                &blob(1),
                &reg(Some(BlobKind::Original), d as u64, d),
            );
        }
        t.insert(&dev(2), &blob(1), &reg(None, 10, 2));
        let got: Vec<_> = t.of_blob(&blob(1)).map(|(d, l)| (d, l.value)).collect();
        assert_eq!(
            got,
            vec![
                (dev(1), Some(BlobKind::Original)),
                (dev(2), None),
                (dev(3), Some(BlobKind::Original)),
            ]
        );
    }

    #[test]
    fn all_is_in_device_then_blob_order() {
        let mut t = HoldingsTable::default();
        t.insert(&dev(2), &blob(1), &reg(Some(BlobKind::Thumb), 1, 2));
        t.insert(&dev(1), &blob(2), &reg(Some(BlobKind::Thumb), 1, 1));
        t.insert(&dev(1), &blob(1), &reg(None, 1, 1));
        let keys: Vec<_> = t.all().into_iter().map(|(d, b, _)| (d, b)).collect();
        assert_eq!(
            keys,
            vec![(dev(1), blob(1)), (dev(1), blob(2)), (dev(2), blob(1))]
        );
    }
}
