//! Instructions of the account custody program, one module per instruction.

pub mod close_grant;
pub mod create_account;
pub mod issue_grant;
pub mod revoke_all_grants;
pub mod set_devices;
pub mod spend_sol;
pub mod spend_token;
pub mod withdraw_sol;
pub mod withdraw_token;

pub use close_grant::*;
pub use create_account::*;
pub use issue_grant::*;
pub use revoke_all_grants::*;
pub use set_devices::*;
pub use spend_sol::*;
pub use spend_token::*;
pub use withdraw_sol::*;
pub use withdraw_token::*;
