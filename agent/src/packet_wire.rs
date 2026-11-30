// SPDX-License-Identifier: AGPL-3.0-or-later
//! In-memory wire shared by the tunnel and device TCP stacks.
use smoltcp::{
    phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken},
    time::Instant,
};
use std::collections::VecDeque;

pub struct Wire {
    pub inbound: VecDeque<Vec<u8>>,
    pub outbound: VecDeque<Vec<u8>>,
    pub output_limit: usize,
    medium: Medium,
    mtu: usize,
}
impl Wire {
    pub fn new(medium: Medium, mtu: usize) -> Self {
        Self {
            inbound: VecDeque::new(),
            outbound: VecDeque::new(),
            output_limit: usize::MAX,
            medium,
            mtu,
        }
    }
}
impl Device for Wire {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;
    fn receive(&mut self, _: Instant) -> Option<(Rx, Tx<'_>)> {
        if self.outbound.len() >= self.output_limit {
            return None;
        }
        Some((Rx(self.inbound.pop_front()?), Tx(&mut self.outbound)))
    }
    fn transmit(&mut self, _: Instant) -> Option<Tx<'_>> {
        (self.outbound.len() < self.output_limit).then_some(Tx(&mut self.outbound))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = self.medium;
        caps.max_transmission_unit = self.mtu;
        caps
    }
}
pub struct Rx(Vec<u8>);
impl RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
pub struct Tx<'a>(&'a mut VecDeque<Vec<u8>>);
impl TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut data = vec![0; len];
        let result = f(&mut data);
        self.0.push_back(data);
        result
    }
}
