// SPDX-License-Identifier: GPL-2.0-or-later

const IC_TAR: u32 = 0x04;
const IC_DATA_CMD: u32 = 0x10;
const IC_INTR_MASK: u32 = 0x30;
const IC_RAW_INTR_STAT: u32 = 0x34;
const IC_CLR_INTR: u32 = 0x40;
const IC_CLR_TX_ABRT: u32 = 0x54;
const IC_CLR_STOP_DET: u32 = 0x60;
const IC_ENABLE: u32 = 0x6c;
const IC_STATUS: u32 = 0x70;
const IC_TX_ABRT_SOURCE: u32 = 0x80;
const IC_ENABLE_STATUS: u32 = 0x9c;

const ENABLE: u32 = 1;
const ABORT: u32 = 1 << 1;
const TFNF: u32 = 1 << 1;
const RFNE: u32 = 1 << 3;
const MASTER_ACTIVITY: u32 = 1 << 5;
const TX_ABRT: u32 = 1 << 6;
const FIFO_ERROR: u32 = (1 << 0) | (1 << 1) | (1 << 3);
const STOP_DET: u32 = 1 << 9;
const READ: u32 = 1 << 8;
const STOP: u32 = 1 << 9;
const RESTART: u32 = 1 << 10;
const CLEANUP_NS: u64 = 25_000_000;

pub trait RegisterIo {
    fn read(&mut self, register: u32) -> Result<u32, i32>;
    fn write(&mut self, register: u32, value: u32) -> Result<(), i32>;
    fn now_ns(&mut self) -> u64;
    fn pause(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io(i32),
    Timeout,
    Abort(u32),
    Fifo,
}

impl From<i32> for Error {
    fn from(value: i32) -> Self {
        Self::Io(value)
    }
}

pub struct Master<'a, I> {
    io: &'a mut I,
    deadline: u64,
    rx_depth: usize,
}

impl<'a, I: RegisterIo> Master<'a, I> {
    /// The caller owns the bus and has applied clock/timing and 7-bit master
    /// configuration. Each message after the first requests a repeated START.
    pub fn transaction(
        io: &'a mut I,
        address: u16,
        rx_depth: usize,
        timeout_ns: u64,
        messages: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let deadline = io.now_ns().saturating_add(timeout_ns);
        let mut master = Self {
            io,
            deadline,
            rx_depth,
        };
        let transfer = (|| {
            master.prepare(address)?;
            messages(&mut master)?;
            master.wait(IC_RAW_INTR_STAT, STOP_DET, true)?;
            master.io.read(IC_CLR_STOP_DET)?;
            master.wait(IC_STATUS, MASTER_ACTIVITY, false)?;
            Ok(())
        })();

        master.finish(transfer.is_err())?;
        transfer
    }

    fn prepare(&mut self, address: u16) -> Result<(), Error> {
        self.io.write(IC_ENABLE, 0)?;
        self.wait_without_irq(IC_ENABLE_STATUS, ENABLE, false, self.deadline)?;
        self.io.write(IC_INTR_MASK, 0)?;
        self.io.read(IC_CLR_INTR)?;
        self.io.write(IC_TAR, u32::from(address))?;
        self.io.write(IC_ENABLE, ENABLE)?;
        self.wait(IC_ENABLE_STATUS, ENABLE, true)
    }

    pub fn write_message(&mut self, bytes: &[u8], restart: bool, last: bool) -> Result<(), Error> {
        for (index, byte) in bytes.iter().enumerate() {
            self.wait(IC_STATUS, TFNF, true)?;
            let flags = command_flags(index, bytes.len(), restart, last);
            self.io.write(IC_DATA_CMD, u32::from(*byte) | flags)?;
        }
        Ok(())
    }

    pub fn read_message(
        &mut self,
        bytes: &mut [u8],
        restart: bool,
        last: bool,
    ) -> Result<(), Error> {
        let len = bytes.len();
        let mut queued = 0;
        for (received, byte) in bytes.iter_mut().enumerate() {
            while queued < len && queued - received < self.rx_depth {
                self.check_interrupt()?;
                if self.io.read(IC_STATUS)? & TFNF == 0 {
                    break;
                }
                let flags = command_flags(queued, len, restart, last);
                self.io.write(IC_DATA_CMD, READ | flags)?;
                queued += 1;
            }
            // If TX was full before any new read could be queued, draining RX
            // cannot make progress. Retry after the transmitter has room.
            if queued == received {
                self.wait(IC_STATUS, TFNF, true)?;
                let flags = command_flags(queued, len, restart, last);
                self.io.write(IC_DATA_CMD, READ | flags)?;
                queued += 1;
            }
            self.wait(IC_STATUS, RFNE, true)?;
            *byte = self.io.read(IC_DATA_CMD)? as u8;
        }
        Ok(())
    }

    fn finish(&mut self, failed: bool) -> Result<(), Error> {
        let deadline = self.io.now_ns().saturating_add(CLEANUP_NS);
        let mut abort = Ok(());
        if failed
            && self.io.read(IC_ENABLE_STATUS)? & ENABLE != 0
            && self.io.read(IC_STATUS)? & MASTER_ACTIVITY != 0
        {
            abort = self
                .io
                .write(IC_ENABLE, ENABLE | ABORT)
                .map_err(Error::from)
                .and_then(|()| self.wait_without_irq(IC_ENABLE, ABORT, false, deadline));
        }
        // Still try to disable the block if ABORT did not complete.
        self.io.write(IC_ENABLE, 0)?;
        self.wait_without_irq(IC_ENABLE_STATUS, ENABLE, false, deadline)?;
        self.io.read(IC_CLR_INTR)?;
        abort
    }

    fn check_interrupt(&mut self) -> Result<(), Error> {
        let raw = self.io.read(IC_RAW_INTR_STAT)?;
        if raw & TX_ABRT != 0 {
            let source = self.io.read(IC_TX_ABRT_SOURCE)?;
            self.io.read(IC_CLR_TX_ABRT)?;
            return Err(Error::Abort(source));
        }
        if raw & FIFO_ERROR != 0 {
            return Err(Error::Fifo);
        }
        if self.io.now_ns() >= self.deadline {
            return Err(Error::Timeout);
        }
        Ok(())
    }

    fn wait(&mut self, register: u32, mask: u32, set: bool) -> Result<(), Error> {
        loop {
            self.check_interrupt()?;
            if (self.io.read(register)? & mask != 0) == set {
                return Ok(());
            }
            self.io.pause();
        }
    }

    fn wait_without_irq(
        &mut self,
        register: u32,
        mask: u32,
        set: bool,
        deadline: u64,
    ) -> Result<(), Error> {
        loop {
            if (self.io.read(register)? & mask != 0) == set {
                return Ok(());
            }
            if self.io.now_ns() >= deadline {
                return Err(Error::Timeout);
            }
            self.io.pause();
        }
    }
}

fn command_flags(index: usize, len: usize, restart: bool, last: bool) -> u32 {
    let mut flags = 0;
    if index == 0 && restart {
        flags |= RESTART;
    }
    if index + 1 == len && last {
        flags |= STOP;
    }
    flags
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
