// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Gaucho Remote peers (deploy/plans/lang/remote.md): paired peers authenticate each other, a caller
//! sends a versioned, typed call naming a program by fingerprint, the receiver asks for the objects it
//! lacks, verifies them and compiles the program with its own compiler, then runs it sealed, with only
//! the reads that both the call's grants and the receiver's policy allow. The call is a fiber of its
//! caller: it can be joined and cancelled from there, and it survives a lost connection only for a while.
//! Built by remote/build.sh with rustc from the compiler's own modules and the wire protocol crate.

pub mod auth;
pub mod caller;
pub mod peer;
pub mod policy;
pub mod program;
pub mod sealed;
pub mod source;
