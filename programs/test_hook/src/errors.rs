//
// Copyright 2026 IOG.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Errors returned by the test transfer hook.

use anchor_lang::prelude::*;

/// Custom errors of the test transfer hook.
#[error_code]
pub enum HookError {
    /// The hook refuses every transfer of this mint.
    #[msg("Transfer rejected by the hook")]
    Rejected,
    /// An arithmetic operation overflowed.
    #[msg("Arithmetic overflow")]
    Overflow,
    /// The authority or the system program is missing from the accounts.
    #[msg("Missing hook accounts")]
    MissingAccounts,
}
