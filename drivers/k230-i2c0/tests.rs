// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use std::{collections::VecDeque, vec, vec::Vec};

#[derive(Default)]
struct Model {
    irq: u32,
    abort_source: u32,
    rx: VecDeque<u8>,
    tx_level: u32,
    writes: Vec<(u32, u32)>,
    reads: Vec<u32>,
}

impl RegisterIo for Model {
    fn read(&mut self, register: u32) -> Result<u32, i32> {
        self.reads.push(register);
        Ok(match register {
            IC_INTR_STAT => self.irq,
            IC_TXFLR => self.tx_level,
            IC_RXFLR => self.rx.len() as u32,
            IC_TX_ABRT_SOURCE => self.abort_source,
            IC_CLR_TX_ABRT => {
                self.abort_source = 0;
                self.irq &= !TX_ABRT;
                0
            }
            IC_CLR_STOP_DET => {
                self.irq &= !STOP_DET;
                0
            }
            IC_DATA_CMD => u32::from(self.rx.pop_front().ok_or(-5)?),
            _ => 0,
        })
    }
    fn write(&mut self, register: u32, value: u32) -> Result<(), i32> {
        self.writes.push((register, value));
        Ok(())
    }
}

struct Packet(bool, Vec<u8>);

impl Messages for [Packet; 2] {
    fn info(&self, index: usize) -> Option<MessageInfo> {
        self.get(index).map(|p| MessageInfo {
            read: p.0,
            len: p.1.len(),
        })
    }
    fn output(&self, index: usize, offset: usize) -> Option<u8> {
        self.get(index)?.1.get(offset).copied()
    }
    fn input(&mut self, index: usize, offset: usize, value: u8) -> bool {
        let Some(byte) = self.get_mut(index).and_then(|item| item.1.get_mut(offset)) else {
            return false;
        };
        *byte = value;
        true
    }
}

fn messages() -> [Packet; 2] {
    [Packet(false, vec![0x03, 0xf0]), Packet(true, vec![0; 2])]
}

#[test]
fn irq_fills_commands_and_stop_drains_final_rx() {
    let mut model = Model {
        irq: TX_EMPTY,
        ..Model::default()
    };
    let mut msgs = messages();
    let mut transfer = Transfer::new(8, 8);
    assert_eq!(transfer.interrupt(&mut model, &mut msgs), Event::InProgress);
    assert_eq!(
        model.writes,
        [
            (IC_DATA_CMD, 3),
            (IC_DATA_CMD, 0xf0),
            (IC_DATA_CMD, READ | RESTART),
            (IC_DATA_CMD, READ | STOP),
            (IC_INTR_MASK, EVENTS)
        ]
    );
    model.irq = RX_FULL | STOP_DET;
    model.rx.extend([0x20, 0x93]);
    assert_eq!(
        transfer.interrupt(&mut model, &mut msgs),
        Event::Finished(Ok(()))
    );
    assert_eq!(msgs[1].1, [0x20, 0x93]);
    assert_eq!(model.irq, RX_FULL);
}

#[test]
fn rx_interrupt_releases_backpressure_with_tx_masked() {
    let mut model = Model {
        irq: TX_EMPTY,
        ..Model::default()
    };
    let mut msgs = messages();
    let mut transfer = Transfer::new(8, 1);
    assert_eq!(transfer.interrupt(&mut model, &mut msgs), Event::InProgress);
    assert_eq!(model.writes.last(), Some(&(IC_INTR_MASK, EVENTS)));
    model.irq = RX_FULL;
    model.rx.push_back(0x20);
    assert_eq!(transfer.interrupt(&mut model, &mut msgs), Event::InProgress);
    assert_eq!(model.writes.last(), Some(&(IC_DATA_CMD, READ | STOP)));
    model.irq = STOP_DET | RX_FULL;
    model.rx.push_back(0x93);
    assert_eq!(
        transfer.interrupt(&mut model, &mut msgs),
        Event::Finished(Ok(()))
    );
}

#[test]
fn tx_level_limits_commands_written_by_one_irq() {
    let mut model = Model {
        irq: TX_EMPTY,
        tx_level: 7,
        ..Model::default()
    };
    let mut transfer = Transfer::new(8, 8);
    assert_eq!(
        transfer.interrupt(&mut model, &mut messages()),
        Event::InProgress
    );
    assert_eq!(model.writes, [(IC_DATA_CMD, 3)]);
}

#[test]
fn abort_takes_priority_over_stop_and_reads_source_before_clear() {
    let mut model = Model {
        irq: TX_ABRT | STOP_DET,
        abort_source: 1,
        ..Model::default()
    };
    let event = Transfer::new(8, 8).interrupt(&mut model, &mut messages());
    assert_eq!(event, Event::Finished(Err(Error::Abort(1))));
    assert_eq!(
        model.reads,
        [IC_INTR_STAT, IC_TX_ABRT_SOURCE, IC_CLR_TX_ABRT]
    );
}

#[test]
fn shared_irq_and_premature_stop_are_distinct() {
    let mut model = Model::default();
    let mut transfer = Transfer::new(8, 8);
    assert_eq!(
        transfer.interrupt(&mut model, &mut messages()),
        Event::Unclaimed
    );
    model.irq = STOP_DET;
    assert_eq!(
        transfer.interrupt(&mut model, &mut messages()),
        Event::Finished(Err(Error::Incomplete))
    );
}
