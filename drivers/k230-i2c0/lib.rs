// SPDX-License-Identifier: GPL-2.0-or-later
#![no_std]

#[cfg(test)]
extern crate std;

mod engine;
pub use engine::{Error, Master, RegisterIo};
