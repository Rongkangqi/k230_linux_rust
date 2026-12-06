// SPDX-License-Identifier: GPL-2.0-or-later
pub const IC_TAR: u32 = 0x04;
const IC_DATA_CMD: u32 = 0x10;
const IC_INTR_STAT: u32 = 0x2c;
pub const IC_INTR_MASK: u32 = 0x30;
pub const IC_CLR_INTR: u32 = 0x40;
const IC_CLR_TX_ABRT: u32 = 0x54;
const IC_CLR_STOP_DET: u32 = 0x60;
pub const IC_ENABLE: u32 = 0x6c;
const IC_TXFLR: u32 = 0x74;
const IC_RXFLR: u32 = 0x78;
const IC_TX_ABRT_SOURCE: u32 = 0x80;

const FIFO_ERROR: u32 = (1 << 0) | (1 << 1) | (1 << 3);
const RX_FULL: u32 = 1 << 2;
const TX_EMPTY: u32 = 1 << 4;
const TX_ABRT: u32 = 1 << 6;
const STOP_DET: u32 = 1 << 9;
const EVENTS: u32 = FIFO_ERROR | RX_FULL | TX_ABRT | STOP_DET;
pub const INITIAL_MASK: u32 = EVENTS | TX_EMPTY;
const READ: u32 = 1 << 8;
const STOP: u32 = 1 << 9;
const RESTART: u32 = 1 << 10;

pub trait RegisterIo {
    fn read(&mut self, register: u32) -> Result<u32, i32>;
    fn write(&mut self, register: u32, value: u32) -> Result<(), i32>;
}

#[derive(Clone, Copy)]
pub struct MessageInfo {
    pub len: usize,
    pub read: bool,
}

pub trait Messages {
    fn info(&self, index: usize) -> Option<MessageInfo>;
    fn output(&self, index: usize, offset: usize) -> Option<u8>;
    fn input(&mut self, index: usize, offset: usize, value: u8) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io(i32),
    Abort(u32),
    Fifo,
    Incomplete,
}

impl From<i32> for Error {
    fn from(code: i32) -> Self {
        Self::Io(code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Unclaimed,
    InProgress,
    Finished(Result<(), Error>),
}

pub struct Transfer {
    tx_index: usize,
    tx_offset: usize,
    rx_index: usize,
    rx_offset: usize,
    reads_pending: usize,
    tx_depth: usize,
    rx_depth: usize,
    mask: u32,
}

impl Transfer {
    pub fn new(tx_depth: usize, rx_depth: usize) -> Self {
        Self {
            tx_index: 0,
            tx_offset: 0,
            rx_index: 0,
            rx_offset: 0,
            reads_pending: 0,
            tx_depth,
            rx_depth,
            mask: INITIAL_MASK,
        }
    }

    pub fn interrupt(&mut self, io: &mut impl RegisterIo, msgs: &mut impl Messages) -> Event {
        match self.handle(io, msgs) {
            Ok(event) => event,
            Err(error) => Event::Finished(Err(error)),
        }
    }

    fn handle(
        &mut self,
        io: &mut impl RegisterIo,
        msgs: &mut impl Messages,
    ) -> Result<Event, Error> {
        // Use masked status to identify our source on a shared Linux IRQ.
        let status = io.read(IC_INTR_STAT)? & self.mask;
        if status == 0 {
            return Ok(Event::Unclaimed);
        }
        if status & TX_ABRT != 0 {
            let source = io.read(IC_TX_ABRT_SOURCE)?;
            io.read(IC_CLR_TX_ABRT)?;
            return Err(Error::Abort(source));
        }
        if status & FIFO_ERROR != 0 {
            return Err(Error::Fifo);
        }

        let received = self.drain_rx(io, msgs)?;
        if status & STOP_DET != 0 {
            io.read(IC_CLR_STOP_DET)?;
            if msgs.info(self.tx_index).is_some() || self.reads_pending != 0 {
                return Err(Error::Incomplete);
            }
            return Ok(Event::Finished(Ok(())));
        }

        // RX frees credits. Keep TX_EMPTY masked when only RX can make progress.
        if status & TX_EMPTY != 0 || received {
            self.fill_tx(io, msgs)?;
        }
        let can_queue = msgs
            .info(self.tx_index)
            .is_some_and(|info| !info.read || self.reads_pending < self.rx_depth);
        let mask = if can_queue { INITIAL_MASK } else { EVENTS };
        if self.mask != mask {
            io.write(IC_INTR_MASK, mask)?;
            self.mask = mask;
        }
        Ok(Event::InProgress)
    }

    fn drain_rx(
        &mut self,
        io: &mut impl RegisterIo,
        msgs: &mut impl Messages,
    ) -> Result<bool, Error> {
        let available = io.read(IC_RXFLR)? as usize;
        if available > self.reads_pending {
            return Err(Error::Fifo);
        }
        for _ in 0..available {
            let info = loop {
                let info = msgs.info(self.rx_index).ok_or(Error::Incomplete)?;
                if info.read {
                    break info;
                }
                self.rx_index += 1;
            };
            let value = io.read(IC_DATA_CMD)? as u8;
            if !msgs.input(self.rx_index, self.rx_offset, value) {
                return Err(Error::Incomplete);
            }
            self.reads_pending -= 1;
            self.rx_offset += 1;
            if self.rx_offset == info.len {
                self.rx_offset = 0;
                self.rx_index += 1;
            }
        }
        Ok(available != 0)
    }

    fn fill_tx(&mut self, io: &mut impl RegisterIo, msgs: &impl Messages) -> Result<(), Error> {
        let room = self.tx_depth.saturating_sub(io.read(IC_TXFLR)? as usize);
        for _ in 0..room {
            let Some(info) = msgs.info(self.tx_index) else {
                break;
            };
            let mut command = if info.read {
                if self.reads_pending == self.rx_depth {
                    break;
                }
                self.reads_pending += 1;
                READ
            } else {
                u32::from(
                    msgs.output(self.tx_index, self.tx_offset)
                        .ok_or(Error::Incomplete)?,
                )
            };
            if self.tx_index != 0 && self.tx_offset == 0 {
                command |= RESTART;
            }
            self.tx_offset += 1;
            if self.tx_offset == info.len {
                self.tx_offset = 0;
                self.tx_index += 1;
                if msgs.info(self.tx_index).is_none() {
                    command |= STOP;
                }
            }
            io.write(IC_DATA_CMD, command)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
