//! Seeds and bounds shared by the program and its clients.

use anchor_lang::{prelude::*, solana_program::bpf_loader_upgradeable, system_program};
use anchor_spl::{associated_token, token, token_2022};

/// Seed prefix of the account PDA, followed by the owner key.
pub const ACCOUNT_SEED: &[u8] = b"account";

/// Seed prefix of the vault PDA, followed by the account key.
pub const VAULT_SEED: &[u8] = b"vault";

/// Seed prefix of a grant PDA, followed by the account key and the little endian grant id.
pub const GRANT_SEED: &[u8] = b"grant";

/// Maximum number of device keys an account can hold.
pub const MAX_DEVICES: usize = 8;

/// Maximum number of allowed recipients a grant can list.
pub const MAX_RECIPIENTS: usize = 8;

/// Maximum number of programs a grant can allow calls to.
pub const MAX_PROGRAMS: usize = 4;

/// Address of the BPF loader v2.
pub const BPF_LOADER_ID: Pubkey = pubkey!("BPFLoader2111111111111111111111111111111111");

/// Address of the deprecated BPF loader.
pub const BPF_LOADER_DEPRECATED_ID: Pubkey = pubkey!("BPFLoader1111111111111111111111111111111111");

/// Address of the loader v4.
pub const LOADER_V4_ID: Pubkey = pubkey!("LoaderV411111111111111111111111111111111111");

/// Programs a grant can never allow calls to.
///
/// They are the system program, SPL Token, Token-2022, the associated token
/// account program, the BPF loaders and this program. With the vault as
/// signer, each could move or reassign vault funds outside the grant's
/// bounds, so a grant naming one is refused at issue.
pub const FORBIDDEN_PROGRAMS: [Pubkey; 9] = [
    system_program::ID,
    token::ID,
    token_2022::ID,
    associated_token::ID,
    bpf_loader_upgradeable::ID,
    BPF_LOADER_ID,
    BPF_LOADER_DEPRECATED_ID,
    LOADER_V4_ID,
    crate::ID_CONST,
];
