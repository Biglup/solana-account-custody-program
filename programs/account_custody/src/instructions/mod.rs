//! Instructions of the account custody program, one module per instruction.

pub mod create_account;
pub mod set_devices;
pub mod withdraw_sol;
pub mod withdraw_token;

pub use create_account::*;
pub use set_devices::*;
pub use withdraw_sol::*;
pub use withdraw_token::*;
