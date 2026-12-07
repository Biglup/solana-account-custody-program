//! Seeds and bounds shared by the program and its clients.

use anchor_lang::{prelude::*, system_program};
use anchor_spl::{associated_token, token, token_2022};
use solana_sdk_ids::{bpf_loader, bpf_loader_deprecated, bpf_loader_upgradeable, loader_v4};

/// Seed prefix of the account PDA, followed by the owner key.
pub const ACCOUNT_SEED: &[u8] = b"account";

/// Seed prefix of the vault PDA, followed by the account key.
pub const VAULT_SEED: &[u8] = b"vault";

/// Seed prefix of a grant PDA, followed by the account key and the little endian grant id.
pub const GRANT_SEED: &[u8] = b"grant";

/// Seed prefix of a grant vault PDA, followed by the account key and the little endian grant id.
pub const GRANT_VAULT_SEED: &[u8] = b"grant_vault";

/// Maximum number of device keys an account can hold.
pub const MAX_DEVICES: usize = 8;

/// Highest threshold an account can set.
///
/// An instruction carries at most three device signers, its device and
/// its optional second and third devices, so no more approvals can be
/// counted.
pub const MAX_THRESHOLD: u8 = 3;

/// Maximum number of allowed recipients a grant can list.
pub const MAX_RECIPIENTS: usize = 8;

/// Maximum number of programs a grant can allow calls to.
pub const MAX_PROGRAMS: usize = 4;

/// Shortest period, in seconds, after which a grant's cap can refill.
pub const MIN_PERIOD: i64 = 60;

/// Programs a grant can never allow calls to.
///
/// They are the system program, SPL Token, Token-2022, the associated token
/// account program, the BPF loaders and this program. With the grant vault
/// as signer, each could act on the grant vault or its tokens outside the
/// grant's bounds, so a grant naming one is refused at issue.
pub const FORBIDDEN_PROGRAMS: [Pubkey; 9] = [
    system_program::ID,
    token::ID,
    token_2022::ID,
    associated_token::ID,
    bpf_loader_upgradeable::ID,
    bpf_loader::ID,
    bpf_loader_deprecated::ID,
    loader_v4::ID,
    crate::ID_CONST,
];
