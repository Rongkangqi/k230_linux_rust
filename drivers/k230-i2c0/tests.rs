// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use std::{collections::VecDeque, vec::Vec};

#[derive(Default)]
struct Model {
    now: u64,
    enable: u32,
    irq: u32,
    active: bool,
    no_ack: bool,
    no_response: bool,
    stuck_enabled: bool,
    stalls: usize,
    response: u8,
    rx: VecDeque<u8>,
    writes: Vec<(u32, u32)>,
}

impl RegisterIo for Model {
    fn read(&mut self, offset: u32) -> Result<u32, i32> {
        Ok(match offset {
            IC_ENABLE | IC_ENABLE_STATUS => self.enable,
            IC_RAW_INTR_STAT => self.irq,
            IC_TX_ABRT_SOURCE => 1,
            IC_CLR_TX_ABRT => {
                self.irq &= !TX_ABRT;
                0
            }
            IC_CLR_STOP_DET => {
                self.irq &= !STOP_DET;
                0
            }
            IC_CLR_INTR => {
                self.irq = 0;
                0
            }
            IC_STATUS => {
                let mut status = 0;
                if self.active {
                    status |= MASTER_ACTIVITY;
                }
                if self.stalls == 0 {
                    status |= TFNF;
                }
                if !self.rx.is_empty() {
                    status |= RFNE;
                }
                self.stalls = self.stalls.saturating_sub(1);
                status
            }
            IC_DATA_CMD => u32::from(self.rx.pop_front().ok_or(-5)?),
            _ => 0,
        })
    }

    fn write(&mut self, offset: u32, value: u32) -> Result<(), i32> {
        self.writes.push((offset, value));
        match offset {
            IC_ENABLE if value & ABORT != 0 => {
                self.enable = ENABLE;
                self.active = false;
                self.rx.clear();
            }
            IC_ENABLE if value == ENABLE || !self.stuck_enabled => self.enable = value,
            IC_DATA_CMD if self.no_ack => self.irq |= TX_ABRT,
            IC_DATA_CMD => {
                self.active = value & STOP == 0 || self.no_response;
                if value & READ != 0 && !self.no_response {
                    self.response += 1;
                    self.rx.push_back(self.response);
                }
                if !self.active {
                    self.irq |= STOP_DET;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn now_ns(&mut self) -> u64 {
        self.now
    }
    fn pause(&mut self) {
        self.now += 10_000;
    }
}

impl Model {
    fn commands(&self) -> Vec<u32> {
        self.writes
            .iter()
            .filter_map(|&(reg, value)| (reg == IC_DATA_CMD).then_some(value))
            .collect()
    }
}

#[test]
fn repeated_start_leaves_stop_only_on_final_read() {
    let mut model = Model {
        response: 0x1f,
        ..Model::default()
    };
    let mut value = [0; 3];
    Master::transaction(&mut model, 0x7e, 2, 100_000, |bus| {
        bus.write_message(&[3, 0xf0], false, false)?;
        bus.read_message(&mut value, true, true)
    })
    .unwrap();
    assert_eq!(value, [0x20, 0x21, 0x22]);
    assert_eq!(
        model.commands(),
        [3, 0xf0, READ | RESTART, READ, READ | STOP]
    );
    assert!(model.writes.contains(&(IC_TAR, 0x7e)));
    assert_eq!(model.enable, 0);
}

#[test]
fn write_and_fifo_backpressure() {
    let mut model = Model {
        stalls: 3,
        ..Model::default()
    };
    Master::transaction(&mut model, 0x7e, 1, 100_000, |bus| {
        bus.write_message(&[0x03, 0xfe, 0x00], false, true)
    })
    .unwrap();
    assert_eq!(model.commands(), [0x03, 0xfe, STOP]);
    assert_eq!(model.now, 30_000);
}

#[test]
fn address_nack_keeps_abort_source() {
    let mut model = Model {
        no_ack: true,
        ..Model::default()
    };
    let err = Master::transaction(&mut model, 0x37, 1, 100_000, |bus| {
        bus.write_message(&[3], false, true)
    });
    assert_eq!(err, Err(Error::Abort(1)));
    assert_eq!(model.enable, 0);
}

#[test]
fn transfer_timeout_aborts_and_disables() {
    let mut model = Model {
        no_response: true,
        ..Model::default()
    };
    assert_eq!(
        Master::transaction(&mut model, 0x7e, 1, 20_000, |bus| {
            bus.read_message(&mut [0], false, true)
        }),
        Err(Error::Timeout)
    );
    assert!(model
        .writes
        .ends_with(&[(IC_ENABLE, ENABLE | ABORT), (IC_ENABLE, 0)]));
    assert_eq!(model.enable, 0);
}

#[test]
fn cleanup_has_its_own_timeout() {
    let mut model = Model {
        stuck_enabled: true,
        ..Model::default()
    };
    assert_eq!(
        Master::transaction(&mut model, 0x7e, 1, 20_000, |bus| {
            bus.write_message(&[3], false, true)
        }),
        Err(Error::Timeout)
    );
    assert_eq!(model.now, CLEANUP_NS);
}
