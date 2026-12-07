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

//! Instructions of the account custody program, one module per instruction.

pub mod call_with_grant;
pub mod close_grant;
pub mod create_account;
pub mod deactivate_stake;
pub mod device_call;
pub mod fund_grant;
pub mod issue_grant;
pub mod renew_grant;
pub mod revoke_all_grants;
pub mod set_devices;
pub mod spend_sol;
pub mod spend_token;
pub mod stake_sol;
pub mod sweep_grant_vault;
pub mod withdraw_sol;
pub mod withdraw_stake;
pub mod withdraw_token;

pub use call_with_grant::*;
pub use close_grant::*;
pub use create_account::*;
pub use deactivate_stake::*;
pub use device_call::*;
pub use fund_grant::*;
pub use issue_grant::*;
pub use renew_grant::*;
pub use revoke_all_grants::*;
pub use set_devices::*;
pub use spend_sol::*;
pub use spend_token::*;
pub use stake_sol::*;
pub use sweep_grant_vault::*;
pub use withdraw_sol::*;
pub use withdraw_stake::*;
pub use withdraw_token::*;
