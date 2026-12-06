// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

#[cfg(test)]
extern crate std;

mod engine;
pub use engine::{
    Error, Event, MessageInfo, Messages, RegisterIo, Transfer, IC_CLR_INTR, IC_ENABLE, IC_TAR,
    INITIAL_MASK,
};
