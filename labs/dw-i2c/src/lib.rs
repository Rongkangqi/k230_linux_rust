#![no_std]

const IC_TAR: u32 = 0x04;
const IC_DATA_CMD: u32 = 0x10;
const IC_RAW_INTR_STAT: u32 = 0x34;
const IC_CLR_TX_ABRT: u32 = 0x54;
const IC_CLR_STOP_DET: u32 = 0x60;
const IC_ENABLE: u32 = 0x6c;
const IC_STATUS: u32 = 0x70;
const IC_TX_ABRT_SOURCE: u32 = 0x80;
const IC_ENABLE_STATUS: u32 = 0x9c;
const TFNF: u32 = 1 << 1;
const RFNE: u32 = 1 << 3;
const MASTER_ACTIVITY: u32 = 1 << 5;
const TX_ABRT: u32 = 1 << 6;
const STOP_DET: u32 = 1 << 9;
const READ: u32 = 1 << 8;
const STOP: u32 = 1 << 9;
const RESTART: u32 = 1 << 10;

pub trait RegisterIo {
    fn read(&mut self, offset: u32) -> u32;
    fn write(&mut self, offset: u32, value: u32);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Enable,
    TxSpace,
    Receive,
    Stop,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidAddress,
    Busy,
    Timeout(Phase),
    Abort(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Transfer(Error),
    DisableTimeout { transfer: Option<Error> },
}

/// Read one byte from a 16-bit device register on an exclusively owned controller.
/// The caller supplies a disabled, idle 7-bit master with empty FIFOs, RESTART
/// enabled, clocks and timings configured, and controller IRQs masked.
pub fn read_reg16(
    io: &mut impl RegisterIo,
    address: u8,
    register: u16,
    polls: u32,
) -> Result<u8, Failure> {
    if address > 0x7f {
        return Err(Failure::Transfer(Error::InvalidAddress));
    }
    if io.read(IC_ENABLE_STATUS) & 1 != 0 || io.read(IC_STATUS) & MASTER_ACTIVITY != 0 {
        return Err(Failure::Transfer(Error::Busy));
    }

    io.read(IC_CLR_STOP_DET);
    io.read(IC_CLR_TX_ABRT);
    io.write(IC_TAR, u32::from(address));
    io.write(IC_ENABLE, 1);
    let result = transfer(io, register, polls);

    io.write(IC_ENABLE, 0);
    if !(0..polls).any(|_| io.read(IC_ENABLE_STATUS) & 1 == 0) {
        return Err(Failure::DisableTimeout {
            transfer: result.err(),
        });
    }
    result.map_err(Failure::Transfer)
}

fn transfer(io: &mut impl RegisterIo, register: u16, polls: u32) -> Result<u8, Error> {
    wait(io, IC_ENABLE_STATUS, 1, true, polls, Phase::Enable)?;
    let [high, low] = register.to_be_bytes();
    for command in [u32::from(high), u32::from(low), READ | RESTART | STOP] {
        wait(io, IC_STATUS, TFNF, true, polls, Phase::TxSpace)?;
        io.write(IC_DATA_CMD, command);
    }
    wait(io, IC_STATUS, RFNE, true, polls, Phase::Receive)?;
    let data = io.read(IC_DATA_CMD) as u8;
    wait(io, IC_RAW_INTR_STAT, STOP_DET, true, polls, Phase::Stop)?;
    io.read(IC_CLR_STOP_DET);
    wait(io, IC_STATUS, MASTER_ACTIVITY, false, polls, Phase::Idle)?;
    Ok(data)
}

fn wait(
    io: &mut impl RegisterIo,
    offset: u32,
    mask: u32,
    set: bool,
    polls: u32,
    phase: Phase,
) -> Result<(), Error> {
    for _ in 0..polls {
        if io.read(IC_RAW_INTR_STAT) & TX_ABRT != 0 {
            let source = io.read(IC_TX_ABRT_SOURCE);
            io.read(IC_CLR_TX_ABRT);
            return Err(Error::Abort(source));
        }
        if (io.read(offset) & mask != 0) == set {
            return Ok(());
        }
    }
    Err(Error::Timeout(phase))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use self::std::vec::Vec;
    use super::*;

    #[derive(Default)]
    struct Model {
        enabled: bool,
        abort_on_command: bool,
        abort: bool,
        lose_response: bool,
        stick_enabled: bool,
        commands: Vec<u32>,
        writes: Vec<(u32, u32)>,
    }

    impl RegisterIo for Model {
        fn read(&mut self, offset: u32) -> u32 {
            let ready = self.commands.len() == 3 && !self.lose_response;
            match offset {
                IC_ENABLE_STATUS => u32::from(self.enabled),
                IC_STATUS => TFNF | if ready { RFNE } else { 0 },
                IC_DATA_CMD => 0x20,
                IC_RAW_INTR_STAT if self.abort => TX_ABRT,
                IC_RAW_INTR_STAT if ready => STOP_DET,
                IC_TX_ABRT_SOURCE => 1,
                IC_CLR_TX_ABRT => {
                    self.abort = false;
                    0
                }
                _ => 0,
            }
        }

        fn write(&mut self, offset: u32, value: u32) {
            self.writes.push((offset, value));
            match offset {
                IC_ENABLE if value == 1 || !self.stick_enabled => self.enabled = value == 1,
                IC_DATA_CMD => {
                    self.commands.push(value);
                    self.abort = self.abort_on_command;
                }
                _ => {}
            }
        }
    }

    #[test]
    fn sends_selector_and_restart_read() {
        let mut model = Model::default();
        assert_eq!(read_reg16(&mut model, 0x7e, 0x03f0, 3), Ok(0x20));
        assert_eq!(model.commands, [0x03, 0xf0, READ | RESTART | STOP]);
        assert_eq!(model.writes.first(), Some(&(IC_TAR, 0x7e)));
        assert!(!model.enabled);
    }

    #[test]
    fn reports_abort_before_clearing_and_disabling() {
        let mut model = Model {
            abort_on_command: true,
            ..Model::default()
        };
        assert_eq!(
            read_reg16(&mut model, 0x7e, 0x03f0, 3),
            Err(Failure::Transfer(Error::Abort(1)))
        );
        assert!(!model.enabled);
        assert!(!model.abort);
    }

    #[test]
    fn receive_timeout_still_disables_master() {
        let mut model = Model {
            lose_response: true,
            ..Model::default()
        };
        assert_eq!(
            read_reg16(&mut model, 0x7e, 0x03f0, 3),
            Err(Failure::Transfer(Error::Timeout(Phase::Receive)))
        );
        assert!(!model.enabled);
    }

    #[test]
    fn reports_master_still_enabled() {
        let mut model = Model {
            stick_enabled: true,
            ..Model::default()
        };
        assert_eq!(
            read_reg16(&mut model, 0x7e, 0x03f0, 3),
            Err(Failure::DisableTimeout { transfer: None })
        );
    }

    #[test]
    fn invalid_target_and_busy_master_leave_registers_unchanged() {
        let mut model = Model {
            enabled: true,
            ..Model::default()
        };
        assert_eq!(
            read_reg16(&mut model, 0x80, 0, 3),
            Err(Failure::Transfer(Error::InvalidAddress))
        );
        assert_eq!(
            read_reg16(&mut model, 0x7e, 0, 3),
            Err(Failure::Transfer(Error::Busy))
        );
        assert!(model.writes.is_empty());
    }
}
