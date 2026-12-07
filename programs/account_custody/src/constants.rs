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

//! Seeds and bounds shared by the program and its clients.

use anchor_lang::{prelude::*, system_program};
use anchor_spl::{associated_token, token, token_2022};
use solana_sdk_ids::{
    bpf_loader, bpf_loader_deprecated, bpf_loader_upgradeable, config, loader_v4, stake, vote,
};

/// Seed prefix of the account PDA, followed by the owner key.
pub const ACCOUNT_SEED: &[u8] = b"account";

/// Seed prefix of the vault PDA, followed by the account key.
pub const VAULT_SEED: &[u8] = b"vault";

/// Seed prefix of a grant PDA, followed by the account key and the little endian grant id.
pub const GRANT_SEED: &[u8] = b"grant";

/// Seed prefix of a grant vault PDA, followed by the account key and the little endian grant id.
pub const GRANT_VAULT_SEED: &[u8] = b"grant_vault";

/// Seed prefix of a stake account PDA, followed by the account key and the little endian stake index.
pub const STAKE_SEED: &[u8] = b"stake";

/// Address of the stake config account, which the stake program still
/// takes when it delegates a stake account.
#[allow(deprecated)]
pub const STAKE_CONFIG: Pubkey = stake::config::ID;

/// Maximum number of devices an account can hold.
pub const MAX_DEVICES: usize = 8;

/// Most Ed25519 devices that can approve one instruction.
///
/// An instruction carries at most three device signers, its device and its
/// second and third devices.
pub const MAX_SIGNERS: usize = 3;

/// Most passkey approvals one instruction can carry.
///
/// A passkey approval and the secp256r1 instruction that verifies it take
/// about 480 bytes of a transaction with browser client data, so a second
/// one would not fit the largest instructions in one transaction.
pub const MAX_PASSKEYS: usize = 1;

/// Highest threshold an account can set.
///
/// Its costliest quorum, two Ed25519 signers, one of them paying the fee,
/// and one passkey with browser client data, fits every instruction that
/// needs the threshold in one legacy transaction, with the largest
/// arguments the program accepts. Other conditions, such as a relayer fee
/// payer or compute budget instructions, need a version 0 transaction
/// with a lookup table, and some need smaller arguments.
pub const MAX_THRESHOLD: u8 = 3;

/// Length of a passkey device key, a compressed P-256 public key.
pub const PASSKEY_KEY_LEN: usize = 33;

/// Domain tag that starts the hashed challenge of a passkey approval.
pub const PASSKEY_DOMAIN: &[u8] = b"solana-account-custody";

/// Longest time, in seconds, a passkey approval can stay valid: its
/// `valid_until` is at most this far ahead of the cluster clock when the
/// approved instruction runs.
pub const MAX_APPROVAL_AGE: i64 = 600;

/// Maximum number of allowed recipients a grant can list.
///
/// With [`MAX_PROGRAMS`], it keeps the largest `issue_grant` within one
/// legacy transaction under the costliest quorum of [`MAX_THRESHOLD`] with
/// browser client data.
pub const MAX_RECIPIENTS: usize = 4;

/// Maximum number of programs a grant can allow calls to.
///
/// A grant lists recipients or programs, never both, so the larger of the
/// two lists bounds the size of `issue_grant` and `renew_grant`.
pub const MAX_PROGRAMS: usize = 4;

/// Shortest period, in seconds, after which a grant's cap can refill.
pub const MIN_PERIOD: i64 = 60;

/// Programs a grant can never allow calls to.
///
/// They are the system program, SPL Token, Token-2022, the associated token
/// account program, the BPF loaders, this program, the stake and vote
/// programs, and the config program with its stake config account. With
/// the grant vault as signer, each could act on the grant vault, its tokens
/// or a stake account outside the grant's bounds, so a grant naming one is
/// refused at issue.
pub const FORBIDDEN_PROGRAMS: [Pubkey; 13] = [
    system_program::ID,
    token::ID,
    token_2022::ID,
    associated_token::ID,
    bpf_loader_upgradeable::ID,
    bpf_loader::ID,
    bpf_loader_deprecated::ID,
    loader_v4::ID,
    crate::ID_CONST,
    stake::ID,
    vote::ID,
    config::ID,
    STAKE_CONFIG,
];
