// Copyright 2026 Lambda World Zen
// SPDX-License-Identifier: Apache-2.0

//! Gaucho's local codebase: sources read only from pinned Git objects (`git`), hash imports locked to
//! verified objects (`lock`), and which definitions an edit reaches (`invalidate`). Objects themselves
//! live in the identity store (`crate::identity::store`); `data` decodes and merges stored data objects; `index` finds definitions by type. Everything here is disposable: it is rebuilt
//! from Git and the lock, never edited by hand.

pub mod data;
pub mod git;
pub mod index;
pub mod invalidate;
pub mod lock;
