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

//! Attack suite.
//!
//! Each test mounts one standard Solana attack as a real transaction and
//! asserts that the program refuses it and that no funds move. The
//! `attack_call_*` tests have a call grant's grantee make its grant vault
//! sign a hostile test exchange instruction, and show that a call takes at
//! most the grant's remaining cap of the grant's mint and nothing else.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{CustodyAccount, CustodyError, Device, Grant, IssueGrantParams, MAX_DEVICES};
use anchor_lang::{
    error::ErrorCode,
    prelude::Pubkey,
    solana_program::{
        instruction::{error::InstructionError, AccountMeta, Instruction},
        program_option::COption,
    },
    system_program,
};
use anchor_spl::{
    associated_token::get_associated_token_address, token_2022::ID as TOKEN_2022_PROGRAM_ID,
};
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use litesvm_token::{
    create_native_mint, get_spl_account,
    spl_token::{
        error::TokenError, instruction as token_instruction, native_mint,
        state::Account as TokenAccount, ID as TOKEN_PROGRAM_ID,
    },
};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_stake_interface::{instruction as stake_instruction, state::StakeAuthorize};
use solana_system_interface::error::SystemError;
use solana_transaction_error::TransactionError;
use test_dex::ID as TEST_DEX_ID;

/// Lamports or tokens deposited to the vault of each attacked account.
const DEPOSIT: u64 = 1_000_000_000;

/// Per call cap of the test grants.
const PER_CALL_CAP: u64 = 100_000_000;

/// Total cap of the test grants.
const CAP: u64 = 250_000_000;

/// Seconds between issuance and the expiry of the test grants.
const LIFETIME: i64 = 3_600;

/// Tokens of mint A moved to each grant vault, more than [`CAP`].
const FUNDS: u64 = 400_000_000;

/// Decimals of the test mints.
const DECIMALS: u8 = 6;

/// An account with a grant to an agent key.
struct Granted {
    /// The account and its devices.
    fixture: Fixture,
    /// Key allowed to spend under the grant.
    grantee: Keypair,
    /// Address of the grant.
    grant: Pubkey,
}

/// Issues grant 0 of `fixture` for `mint` to a new grantee with the given caps.
fn grant_with_caps(
    svm: &mut LiteSVM,
    fixture: Fixture,
    mint: Option<Pubkey>,
    per_call_cap: u64,
    cap: u64,
) -> Granted {
    let grantee = funded_keypair(svm);
    let params = IssueGrantParams {
        grantee: grantee.pubkey(),
        mint,
        per_call_cap,
        cap,
        period: 0,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    };
    let grant = issue_grant(svm, &fixture.owner, &fixture.address, 0, params);
    Granted {
        fixture,
        grantee,
        grant,
    }
}

/// Creates an account holding [`DEPOSIT`] lamports and a SOL grant with the given caps.
fn sol_grant_with_caps(svm: &mut LiteSVM, per_call_cap: u64, cap: u64) -> Granted {
    let fixture = account_with_two_devices(svm);
    let depositor = funded_keypair(svm);
    transfer_sol(svm, &depositor, &fixture.vault, DEPOSIT);
    grant_with_caps(svm, fixture, None, per_call_cap, cap)
}

/// Creates an account holding [`DEPOSIT`] lamports and a SOL grant.
fn sol_grant(svm: &mut LiteSVM) -> Granted {
    sol_grant_with_caps(svm, PER_CALL_CAP, CAP)
}

/// An account holding tokens and a grant for their mint.
struct TokenGranted {
    /// The account, its grantee and grant.
    granted: Granted,
    /// Mint of the granted token.
    mint: Pubkey,
    /// Vault token account holding [`DEPOSIT`] tokens.
    vault_ata: Pubkey,
    /// Token account of the grantee for the mint.
    destination: Pubkey,
}

/// Creates an account holding [`DEPOSIT`] tokens and a grant for their mint.
fn token_grant(svm: &mut LiteSVM) -> TokenGranted {
    let fixture = account_with_two_devices(svm);
    let (mint, vault_ata) = deposit_tokens(svm, &fixture.vault, DEPOSIT);
    let granted = grant_with_caps(svm, fixture, Some(mint), PER_CALL_CAP, CAP);
    let destination = create_ata(svm, &granted.grantee, &mint, &granted.grantee.pubkey());
    TokenGranted {
        granted,
        mint,
        vault_ata,
        destination,
    }
}

/// Builds a `spend_sol` of [`PER_CALL_CAP`] to the grantee, signed by the grantee.
fn spend_sol_to_grantee(granted: &Granted) -> Instruction {
    spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        PER_CALL_CAP,
    )
}

/// Builds a `spend_token` of [`PER_CALL_CAP`] to the grantee, signed by the grantee.
fn spend_token_to_grantee(token: &TokenGranted) -> Instruction {
    spend_token_ix(
        &token.granted.grantee.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
        &token.mint,
        &token.vault_ata,
        &token.destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    )
}

/// Returns `ix` with every reference to `from` pointing to `to` instead.
fn substitute(mut ix: Instruction, from: &Pubkey, to: &Pubkey) -> Instruction {
    for meta in ix.accounts.iter_mut().filter(|meta| meta.pubkey == *from) {
        meta.pubkey = *to;
    }
    ix
}

/// Returns `ix` with `key` marked as a signer or not as `is_signer` says.
fn with_signer(mut ix: Instruction, key: &Pubkey, is_signer: bool) -> Instruction {
    for meta in ix.accounts.iter_mut().filter(|meta| meta.pubkey == *key) {
        meta.is_signer = is_signer;
    }
    ix
}

/// Returns `ix` with `key` still listed but no longer marked as a signer.
fn without_signer(ix: Instruction, key: &Pubkey) -> Instruction {
    with_signer(ix, key, false)
}

/// Returns the remaining cap of `grant`.
fn remaining(svm: &LiteSVM, grant: &Pubkey) -> u64 {
    fetch::<Grant>(svm, grant).remaining
}

/// A device of one account cannot withdraw tokens from another user's account.
#[test]
fn attack_account_substitution_other_users_account() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = account_with_two_devices(&mut svm);
    let (mint, victim_ata) = deposit_tokens(&mut svm, &victim.vault, DEPOSIT);
    let destination = create_ata(&mut svm, &attacker.owner, &mint, &attacker.owner.pubkey());
    let ix = withdraw_token_ix(
        &attacker.owner.pubkey(),
        &victim.address,
        &mint,
        &victim_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        DEPOSIT,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &attacker.owner, &[]),
        CustodyError::NotDevice,
    );
    assert_eq!(token_balance(&svm, &victim_ata), DEPOSIT);
}

/// A device of one account cannot pair its own account with another user's vault.
#[test]
fn attack_account_substitution_other_users_vault() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &victim.vault, DEPOSIT);
    let ix = withdraw_sol_ix(
        &attacker.owner.pubkey(),
        &attacker.address,
        &attacker.owner.pubkey(),
        DEPOSIT,
    );
    let ix = substitute(ix, &attacker.vault, &victim.vault);

    assert_anchor_error(
        send(&mut svm, &[ix], &attacker.owner, &[]),
        ErrorCode::ConstraintSeeds,
    );
    assert_eq!(balance(&svm, &victim.vault), DEPOSIT);
}

/// An account with the right layout owned by another program is never taken as a custody account.
#[test]
fn attack_account_substitution_fake_account_owned_by_another_program() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &victim.vault, DEPOSIT);
    let attacker = funded_keypair(&mut svm);
    let fake = Pubkey::new_unique();
    let forged = CustodyAccount {
        devices: ed25519_devices(&[attacker.pubkey()]),
        ..fetch(&svm, &victim.address)
    };
    forge_account(
        &mut svm,
        &victim.address,
        &fake,
        &Pubkey::new_unique(),
        &forged,
    );
    let ix = withdraw_sol_ix(&attacker.pubkey(), &fake, &attacker.pubkey(), DEPOSIT);
    let ix = substitute(ix, &vault_pda(&fake).0, &victim.vault);

    assert_anchor_error(
        send(&mut svm, &[ix], &attacker, &[]),
        ErrorCode::AccountOwnedByWrongProgram,
    );
    assert_eq!(balance(&svm, &victim.vault), DEPOSIT);
}

/// A grant is never taken as a custody account, nor a custody account as a grant.
#[test]
fn attack_type_confusion_grant_as_account_and_account_as_grant() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let owner = &granted.fixture.owner;
    let account_before = svm
        .get_account(&granted.fixture.address)
        .expect("account not found");
    let grant_before = svm.get_account(&granted.grant).expect("grant not found");
    let grant_as_account = substitute(
        withdraw_sol_ix(
            &owner.pubkey(),
            &granted.fixture.address,
            &owner.pubkey(),
            DEPOSIT,
        ),
        &granted.fixture.address,
        &granted.grant,
    );
    let account_as_grant = close_grant_ix(
        &owner.pubkey(),
        &granted.fixture.address,
        &granted.fixture.address,
    );

    assert_anchor_error(
        send(&mut svm, &[grant_as_account], owner, &[]),
        ErrorCode::AccountDiscriminatorMismatch,
    );
    assert_anchor_error(
        send(&mut svm, &[account_as_grant], owner, &[]),
        ErrorCode::AccountDiscriminatorMismatch,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
    assert_eq!(
        svm.get_account(&granted.fixture.address),
        Some(account_before)
    );
    assert_eq!(svm.get_account(&granted.grant), Some(grant_before));
}

/// A token grant of one account cannot spend from another account's vault.
#[test]
fn attack_grant_substitution_token_grant_of_another_account() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let (mint, victim_ata) = deposit_tokens(&mut svm, &victim.vault, DEPOSIT);
    let fixture = account_with_two_devices(&mut svm);
    let granted = grant_with_caps(&mut svm, fixture, Some(mint), PER_CALL_CAP, CAP);
    let destination = create_ata(&mut svm, &granted.grantee, &mint, &granted.grantee.pubkey());
    let ix = spend_token_ix(
        &granted.grantee.pubkey(),
        &victim.address,
        &granted.grant,
        &mint,
        &victim_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::ConstraintHasOne,
    );
    assert_eq!(token_balance(&svm, &victim_ata), DEPOSIT);
}

/// A grant with the right layout owned by another program is never taken as a grant.
#[test]
fn attack_grant_substitution_fake_grant_owned_by_another_program() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let fake = Pubkey::new_unique();
    let forged = Grant {
        grantee: attacker.pubkey(),
        per_call_cap: u64::MAX,
        remaining: u64::MAX,
        ..fetch(&svm, &granted.grant)
    };
    forge_account(
        &mut svm,
        &granted.grant,
        &fake,
        &Pubkey::new_unique(),
        &forged,
    );
    let ix = spend_sol_ix(
        &attacker.pubkey(),
        &granted.fixture.address,
        &fake,
        &attacker.pubkey(),
        DEPOSIT,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &attacker, &[]),
        ErrorCode::AccountOwnedByWrongProgram,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
}

/// A grantee cannot pass a vault that is not derived from the account.
#[test]
fn attack_pda_spoofing_vault_not_derived() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let fake_vault = funded_keypair(&mut svm);
    let ix = substitute(
        spend_sol_to_grantee(&granted),
        &granted.fixture.vault,
        &fake_vault.pubkey(),
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::ConstraintSeeds,
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

/// A custody account stored at an address not derived from its owner is rejected.
#[test]
fn attack_pda_spoofing_account_not_derived() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &victim.vault, DEPOSIT);
    let attacker = funded_keypair(&mut svm);
    let fake = Pubkey::new_unique();
    let forged = CustodyAccount {
        devices: ed25519_devices(&[attacker.pubkey()]),
        ..fetch(&svm, &victim.address)
    };
    forge_account(
        &mut svm,
        &victim.address,
        &fake,
        &account_custody::ID,
        &forged,
    );
    let ix = withdraw_sol_ix(&attacker.pubkey(), &fake, &attacker.pubkey(), DEPOSIT);
    let ix = substitute(ix, &vault_pda(&fake).0, &victim.vault);

    assert_anchor_error(
        send(&mut svm, &[ix], &attacker, &[]),
        ErrorCode::ConstraintSeeds,
    );
    assert_eq!(balance(&svm, &victim.vault), DEPOSIT);
}

/// A grant cannot be issued at a grant address derived from another account.
#[test]
fn attack_pda_spoofing_grant_of_another_account_at_issue() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let other = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: None,
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    };
    let ix = issue_grant_ix(
        &fixture.owner.pubkey(),
        &fixture.owner.pubkey(),
        &fixture.address,
        0,
        params,
    );
    let ix = substitute(
        ix,
        &grant_pda(&fixture.address, 0).0,
        &grant_pda(&other.address, 0).0,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::ConstraintSeeds,
    );
    assert!(svm.get_account(&grant_pda(&other.address, 0).0).is_none());
}

/// A grant cannot be created at a keypair address of the issuer's choice.
#[test]
fn attack_pda_spoofing_grant_at_keypair_address() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let fake_grant = Keypair::new();
    let params = IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: None,
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    };
    let ix = issue_grant_ix(
        &fixture.owner.pubkey(),
        &fixture.owner.pubkey(),
        &fixture.address,
        0,
        params,
    );
    let ix = substitute(ix, &grant_pda(&fixture.address, 0).0, &fake_grant.pubkey());
    let ix = with_signer(ix, &fake_grant.pubkey(), true);

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[&fake_grant]),
        ErrorCode::ConstraintSeeds,
    );
    assert!(svm.get_account(&fake_grant.pubkey()).is_none());
}

/// Nobody can create an account for an owner key that does not sign.
#[test]
fn attack_missing_signer_owner_on_create_account() {
    let mut svm = setup();
    let victim = Pubkey::new_unique();
    let attacker = funded_keypair(&mut svm);
    let ix = create_account_ix(
        &victim,
        &attacker.pubkey(),
        ed25519_devices(&[victim, attacker.pubkey()]),
        1,
    );

    assert_anchor_error(
        send(&mut svm, &[without_signer(ix, &victim)], &attacker, &[]),
        ErrorCode::AccountNotSigner,
    );
    assert!(svm.get_account(&account_pda(&victim).0).is_none());
}

/// Listing a device without its signature cannot replace the device list.
#[test]
fn attack_missing_signer_device_on_set_devices() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let ix = set_devices_ix(
        &victim.owner.pubkey(),
        &victim.address,
        ed25519_devices(&[attacker.pubkey()]),
        1,
    );

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &victim.owner.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    let account: CustodyAccount = fetch(&svm, &victim.address);
    assert!(!account
        .devices
        .contains(&Device::Ed25519(attacker.pubkey())));
}

/// Listing a device without its signature cannot withdraw from the vault.
#[test]
fn attack_missing_signer_device_on_withdraw_sol() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &attacker, &victim.vault, DEPOSIT);
    let ix = withdraw_sol_ix(
        &victim.owner.pubkey(),
        &victim.address,
        &attacker.pubkey(),
        DEPOSIT,
    );

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &victim.owner.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    assert_eq!(balance(&svm, &victim.vault), DEPOSIT);
}

/// One stolen device of a two of two account cannot withdraw by listing the
/// other device as an approver without its signature.
#[test]
fn attack_missing_signer_approver_on_withdraw_sol() {
    let mut svm = setup();
    let stolen = funded_keypair(&mut svm);
    let other = Pubkey::new_unique();
    let address = create_account(
        &mut svm,
        &stolen,
        ed25519_devices(&[stolen.pubkey(), other]),
        2,
    );
    let vault = vault_pda(&address).0;
    transfer_sol(&mut svm, &stolen, &vault, DEPOSIT);
    let ix = withdraw_sol_ix(&stolen.pubkey(), &address, &stolen.pubkey(), DEPOSIT);
    let ix = with_approvals(ix, &[&other]);

    assert_anchor_error(
        send(&mut svm, &[without_signer(ix, &other)], &stolen, &[]),
        ErrorCode::AccountNotSigner,
    );
    assert_eq!(balance(&svm, &vault), DEPOSIT);
}

/// Listing a device without its signature cannot issue a grant.
#[test]
fn attack_missing_signer_device_on_issue_grant() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let params = IssueGrantParams {
        grantee: attacker.pubkey(),
        mint: None,
        per_call_cap: u64::MAX,
        cap: u64::MAX,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    };
    let ix = issue_grant_ix(
        &victim.owner.pubkey(),
        &attacker.pubkey(),
        &victim.address,
        0,
        params,
    );

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &victim.owner.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    assert!(svm.get_account(&grant_pda(&victim.address, 0).0).is_none());
}

/// Listing a device without its signature cannot withdraw tokens from the vault.
#[test]
fn attack_missing_signer_device_on_withdraw_token() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &victim.vault, DEPOSIT);
    let destination = create_ata(&mut svm, &attacker, &mint, &attacker.pubkey());
    let ix = withdraw_token_ix(
        &victim.owner.pubkey(),
        &victim.address,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        DEPOSIT,
    );

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &victim.owner.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT);
}

/// Listing a device without its signature cannot close a grant.
#[test]
fn attack_missing_signer_device_on_close_grant() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let ix = close_grant_ix(
        &granted.fixture.owner.pubkey(),
        &granted.fixture.address,
        &granted.grant,
    );

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &granted.fixture.owner.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    assert!(svm.get_account(&granted.grant).is_some());
}

/// Listing a device without its signature cannot revoke every grant.
#[test]
fn attack_missing_signer_device_on_revoke_all_grants() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let ix = revoke_all_grants_ix(&victim.owner.pubkey(), &victim.address);

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &victim.owner.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    let account: CustodyAccount = fetch(&svm, &victim.address);
    assert_eq!(account.generation, 0);
}

/// Listing the grantee without its signature cannot spend SOL under the grant.
#[test]
fn attack_missing_signer_grantee_on_spend_sol() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &attacker.pubkey(),
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(
            &mut svm,
            &[without_signer(ix, &granted.grantee.pubkey())],
            &attacker,
            &[],
        ),
        ErrorCode::AccountNotSigner,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
}

/// Listing the grantee without its signature cannot spend tokens under the grant.
#[test]
fn attack_missing_signer_grantee_on_spend_token() {
    let mut svm = setup();
    let token = token_grant(&mut svm);
    let attacker = funded_keypair(&mut svm);
    let ix = without_signer(
        spend_token_to_grantee(&token),
        &token.granted.grantee.pubkey(),
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &attacker, &[]),
        ErrorCode::AccountNotSigner,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

/// Only the vault's associated token account can be spent from, not another vault token account.
#[test]
fn attack_token_substitution_source_not_vault_ata() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issuer = funded_keypair(&mut svm);
    let mint = create_mint(&mut svm, &issuer, &issuer.pubkey(), 6, &TOKEN_PROGRAM_ID);
    create_ata(&mut svm, &issuer, &mint, &fixture.vault);
    let side_account = create_token_account(&mut svm, &issuer, &mint, &fixture.vault);
    mint_to(&mut svm, &issuer, &mint, &issuer, &side_account, DEPOSIT);
    let granted = grant_with_caps(&mut svm, fixture, Some(mint), PER_CALL_CAP, CAP);
    let destination = create_ata(&mut svm, &granted.grantee, &mint, &granted.grantee.pubkey());
    let ix = spend_token_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &mint,
        &side_account,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::ConstraintAssociated,
    );
    assert_eq!(token_balance(&svm, &side_account), DEPOSIT);
}

/// A grantee cannot pass another account's vault along with that vault's token account.
#[test]
fn attack_token_substitution_source_and_vault_of_another_account() {
    let mut svm = setup();
    let victim = account_with_two_devices(&mut svm);
    let (mint, victim_ata) = deposit_tokens(&mut svm, &victim.vault, DEPOSIT);
    let fixture = account_with_two_devices(&mut svm);
    let granted = grant_with_caps(&mut svm, fixture, Some(mint), PER_CALL_CAP, CAP);
    let destination = create_ata(&mut svm, &granted.grantee, &mint, &granted.grantee.pubkey());
    let ix = spend_token_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &mint,
        &victim_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );
    let ix = substitute(ix, &granted.fixture.vault, &victim.vault);

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::ConstraintSeeds,
    );
    assert_eq!(token_balance(&svm, &victim_ata), DEPOSIT);
}

/// An allowed recipient still only receives through a token account of the granted mint.
#[test]
fn attack_token_substitution_destination_of_another_mint_for_listed_recipient() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT);
    let (other_mint, other_vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT);
    let recipient = Pubkey::new_unique();
    let grantee = funded_keypair(&mut svm);
    let params = IssueGrantParams {
        grantee: grantee.pubkey(),
        mint: Some(mint),
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![recipient],
        programs: vec![],
    };
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
    let destination = create_ata(&mut svm, &grantee, &other_mint, &recipient);
    let ix = spend_token_ix(
        &grantee.pubkey(),
        &fixture.address,
        &grant,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &grantee, &[]),
        CustodyError::WrongMint,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &other_vault_ata), DEPOSIT);
}

/// A program posing as the SPL Token program is never invoked with the vault signature.
#[test]
fn attack_program_substitution_fake_token_program() {
    let mut svm = setup();
    let token = token_grant(&mut svm);
    let ix = substitute(
        spend_token_to_grantee(&token),
        &litesvm_token::spl_token::ID,
        &account_custody::ID,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &token.granted.grantee, &[]),
        ErrorCode::InvalidProgramId,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

/// A program posing as the system program is never invoked with the vault signature.
#[test]
fn attack_program_substitution_fake_system_program() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let ix = substitute(
        spend_sol_to_grantee(&granted),
        &anchor_lang::system_program::ID,
        &account_custody::ID,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::InvalidProgramId,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
}

/// A transfer hook that lists the vault as a writable signer gets neither privilege.
#[test]
fn attack_transfer_hook_lists_vault_as_signer() {
    let mut svm = setup_with_test_hook();
    let fixture = account_with_two_devices(&mut svm);
    let vault = fixture.vault;
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &vault, DEPOSIT);
    let mode = HookMode::Steal { authority: vault };
    let (mint, vault_ata) = deposit_hooked_tokens(&mut svm, &vault, mode, DEPOSIT);
    let granted = grant_with_caps(&mut svm, fixture, Some(mint), PER_CALL_CAP, CAP);
    let grantee = granted.grantee.pubkey();
    let destination = create_ata(&mut svm, &granted.grantee, &mint, &grantee);
    let spend = spend_token_ix(
        &grantee,
        &granted.fixture.address,
        &granted.grant,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        PER_CALL_CAP,
    );
    let mut ix = with_hook_accounts(spend, &mint);
    ix.accounts.extend([
        AccountMeta::new(vault, false),
        AccountMeta::new_readonly(system_program::ID, false),
    ]);
    let counter = hook_counter_pda(&mint);
    let counter_lamports = balance(&svm, &counter);

    assert_transaction_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        TransactionError::InstructionError(0, InstructionError::PrivilegeEscalation),
    );
    assert_eq!(balance(&svm, &vault), DEPOSIT);
    assert_eq!(balance(&svm, &counter), counter_lamports);
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &destination), 0);
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

/// A SOL grant closed earlier in the same transaction cannot be spent.
#[test]
fn attack_closed_grant_revival_same_transaction() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let owner = &granted.fixture.owner;
    let close = close_grant_ix(&owner.pubkey(), &granted.fixture.address, &granted.grant);
    let spend = spend_sol_to_grantee(&granted);

    assert_anchor_error(
        send(&mut svm, &[close, spend], owner, &[&granted.grantee]),
        ErrorCode::AccountNotInitialized,
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP);
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
}

/// A token grant closed earlier in the same transaction cannot be spent.
#[test]
fn attack_closed_grant_revival_token_same_transaction() {
    let mut svm = setup();
    let token = token_grant(&mut svm);
    let owner = &token.granted.fixture.owner;
    let close = close_grant_ix(
        &owner.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
    );
    let spend = spend_token_to_grantee(&token);

    assert_anchor_error(
        send(&mut svm, &[close, spend], owner, &[&token.granted.grantee]),
        ErrorCode::AccountNotInitialized,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

/// A closed token grant cannot be spent in a later transaction.
#[test]
fn attack_closed_grant_revival_token_later_transaction() {
    let mut svm = setup();
    let token = token_grant(&mut svm);
    let owner = &token.granted.fixture.owner;
    let ix = close_grant_ix(
        &owner.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
    );
    send(&mut svm, &[ix], owner, &[]).expect("close_grant failed");

    assert_anchor_error(
        send(
            &mut svm,
            &[spend_token_to_grantee(&token)],
            &token.granted.grantee,
            &[],
        ),
        ErrorCode::AccountNotInitialized,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

/// Refunding a closed grant's rent in the closing transaction does not bring it back.
#[test]
fn attack_closed_grant_revival_refunded_rent() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let owner = &granted.fixture.owner;
    let rent = balance(&svm, &granted.grant);
    let close = close_grant_ix(&owner.pubkey(), &granted.fixture.address, &granted.grant);
    let refund =
        solana_system_interface::instruction::transfer(&owner.pubkey(), &granted.grant, rent);
    send(&mut svm, &[close, refund], owner, &[]).expect("close and refund failed");
    let vault_balance = balance(&svm, &granted.fixture.vault);

    assert_anchor_error(
        send(
            &mut svm,
            &[spend_sol_to_grantee(&granted)],
            &granted.grantee,
            &[],
        ),
        ErrorCode::AccountOwnedByWrongProgram,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), vault_balance);
}

/// A closed grant id is never issued again, so its address cannot be recreated.
#[test]
fn attack_closed_grant_revival_reissue_at_closed_id() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let owner = &granted.fixture.owner;
    let ix = close_grant_ix(&owner.pubkey(), &granted.fixture.address, &granted.grant);
    send(&mut svm, &[ix], owner, &[]).expect("close_grant failed");
    let params = IssueGrantParams {
        grantee: granted.grantee.pubkey(),
        mint: None,
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    };
    let ix = issue_grant_ix(
        &owner.pubkey(),
        &owner.pubkey(),
        &granted.fixture.address,
        0,
        params,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], owner, &[]),
        ErrorCode::ConstraintSeeds,
    );
    assert!(svm.get_account(&granted.grant).is_none());
}

/// A spend of `u64::MAX` is refused by the per call cap.
#[test]
fn attack_arithmetic_amount_u64_max() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm);
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        u64::MAX,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        CustodyError::PerCallCapExceeded,
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

/// Caps at `u64::MAX` never let a spend move more than the vault holds.
#[test]
fn attack_arithmetic_max_caps_cannot_overdraw_vault() {
    let mut svm = setup();
    let granted = sol_grant_with_caps(&mut svm, u64::MAX, u64::MAX);
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        u64::MAX,
    );

    assert_system_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        SystemError::ResultWithNegativeLamports,
    );
    assert_eq!(remaining(&svm, &granted.grant), u64::MAX);
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
}

/// Caps at `u64::MAX` never let a token spend move more than the vault token account holds.
#[test]
fn attack_arithmetic_max_caps_cannot_overdraw_token_vault() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &fixture.vault, DEPOSIT);
    let granted = grant_with_caps(&mut svm, fixture, Some(mint), u64::MAX, u64::MAX);
    let destination = create_ata(&mut svm, &granted.grantee, &mint, &granted.grantee.pubkey());
    let ix = spend_token_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        u64::MAX,
    );

    assert_token_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        TokenError::InsufficientFunds,
    );
    assert_eq!(remaining(&svm, &granted.grant), u64::MAX);
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &destination), 0);
}

/// The remaining cap never wraps below zero, even from `u64::MAX`.
#[test]
fn attack_arithmetic_max_cap_does_not_wrap() {
    let mut svm = setup();
    let granted = sol_grant_with_caps(&mut svm, u64::MAX, u64::MAX);
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        PER_CALL_CAP,
    );
    send(&mut svm, &[ix], &granted.grantee, &[]).expect("spend_sol failed");
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        u64::MAX,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        CustodyError::CapExceeded,
    );
    assert_eq!(remaining(&svm, &granted.grant), u64::MAX - PER_CALL_CAP);
    assert_eq!(
        balance(&svm, &granted.fixture.vault),
        DEPOSIT - PER_CALL_CAP
    );
}

/// The next grant id never wraps, so grant ids are never reused.
#[test]
fn attack_arithmetic_next_grant_id_cannot_wrap() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let account = CustodyAccount {
        next_grant_id: u64::MAX,
        ..fetch(&svm, &fixture.address)
    };
    overwrite_account(&mut svm, &fixture.address, &account);
    let params = IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: None,
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    };
    let ix = issue_grant_ix(
        &fixture.owner.pubkey(),
        &fixture.owner.pubkey(),
        &fixture.address,
        u64::MAX,
        params,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        CustodyError::Overflow,
    );
    assert!(svm
        .get_account(&grant_pda(&fixture.address, u64::MAX).0)
        .is_none());
}

/// The generation never wraps back to a value under which revoked grants were issued.
#[test]
fn attack_generation_wrap_revoke_at_max_generation() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let account = CustodyAccount {
        generation: u64::MAX,
        ..fetch(&svm, &fixture.address)
    };
    overwrite_account(&mut svm, &fixture.address, &account);
    let ix = revoke_all_grants_ix(&fixture.owner.pubkey(), &fixture.address);

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        CustodyError::Overflow,
    );
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(account.generation, u64::MAX);
}

/// A device cannot fill every device slot with its own key.
#[test]
fn attack_duplicate_devices_signer_fills_every_slot() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let ix = set_devices_ix(
        &fixture.owner.pubkey(),
        &fixture.address,
        ed25519_devices(&[fixture.owner.pubkey(); MAX_DEVICES]),
        1,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        CustodyError::DuplicateDevice,
    );
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(
        account.devices,
        ed25519_devices(&[fixture.owner.pubkey(), fixture.second_device.pubkey()])
    );
}

/// An account holding mint A next to the test exchange pool.
struct Pooled {
    /// The account and its devices.
    fixture: Fixture,
    /// The test exchange pool.
    pool: Pool,
    /// Vault token account of mint A, holding what is not funded to grants.
    vault_a: Pubkey,
}

/// A call grant of mint A that allows calls to the test exchange, with its
/// funded grant vault.
struct CallGranted {
    /// Grant id within the account.
    id: u64,
    /// Key allowed to call under the grant.
    grantee: Keypair,
    /// Address of the grant.
    grant: Pubkey,
    /// Grant vault of the grant, holding [`DEPOSIT`] lamports.
    grant_vault: Pubkey,
    /// Grant vault token account of mint A, holding [`FUNDS`].
    grant_vault_a: Pubkey,
    /// Grant vault token account of mint B, holding [`DEPOSIT`].
    grant_vault_b: Pubkey,
}

/// Creates a pool and an account holding [`DEPOSIT`] of mint A.
fn pooled(svm: &mut LiteSVM) -> Pooled {
    let pool = create_pool(svm, &TOKEN_PROGRAM_ID);
    let fixture = account_with_two_devices(svm);
    let vault_a = create_ata(svm, &fixture.owner, &pool.mint_a, &fixture.vault);
    mint_to(
        svm,
        &fixture.owner,
        &pool.mint_a,
        &pool.issuer,
        &vault_a,
        DEPOSIT,
    );
    Pooled {
        fixture,
        pool,
        vault_a,
    }
}

/// Issues call grant `id` of mint A, funds its grant vault with [`FUNDS`]
/// of mint A, and gives the grant vault [`DEPOSIT`] of mint B and
/// [`DEPOSIT`] lamports.
fn call_grant(svm: &mut LiteSVM, pooled: &Pooled, id: u64) -> CallGranted {
    let owner = &pooled.fixture.owner;
    let address = pooled.fixture.address;
    let pool = &pooled.pool;
    let grantee = funded_keypair(svm);
    let params = IssueGrantParams {
        grantee: grantee.pubkey(),
        mint: Some(pool.mint_a),
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs: vec![TEST_DEX_ID],
    };
    let grant = issue_grant(svm, owner, &address, id, params);
    let fund = fund_grant_ix(
        &owner.pubkey(),
        &owner.pubkey(),
        &address,
        id,
        &pool.mint_a,
        &TOKEN_PROGRAM_ID,
        FUNDS,
    );
    send(svm, &[fund], owner, &[]).expect("fund_grant failed");
    let grant_vault = grant_vault_pda(&address, id);
    let grant_vault_b = create_ata(svm, owner, &pool.mint_b, &grant_vault);
    mint_to(
        svm,
        owner,
        &pool.mint_b,
        &pool.issuer,
        &grant_vault_b,
        DEPOSIT,
    );
    let depositor = funded_keypair(svm);
    transfer_sol(svm, &depositor, &grant_vault, DEPOSIT);
    CallGranted {
        id,
        grantee,
        grant,
        grant_vault,
        grant_vault_a: get_associated_token_address(&grant_vault, &pool.mint_a),
        grant_vault_b,
    }
}

/// Creates a pool, an account and its call grant 0.
fn call_granted(svm: &mut LiteSVM) -> (Pooled, CallGranted) {
    let pooled = pooled(svm);
    let grant = call_grant(svm, &pooled, 0);
    (pooled, grant)
}

/// Sends `inner` under `grant` through `call_with_grant`, with the grant
/// vault as signer, signed by the grantee.
fn call(
    svm: &mut LiteSVM,
    pooled: &Pooled,
    grant: &CallGranted,
    inner: Instruction,
) -> TransactionResult {
    let ix = call_with_grant_ix(
        &grant.grantee.pubkey(),
        &pooled.fixture.address,
        grant.id,
        inner,
    );
    send(svm, &[ix], &grant.grantee, &[])
}

/// Builds a test exchange `take_more` of `amount` of mint A from the grant
/// vault into the pool, which takes twice `amount` and pays nothing back.
fn take_more_from_grant_vault(pooled: &Pooled, grant: &CallGranted, amount: u64) -> Instruction {
    take_more_ix(
        &grant.grant_vault,
        &pooled.pool.mint_a,
        &grant.grant_vault_a,
        &pooled.pool.pool_a,
        amount,
    )
}

/// Builds an SPL Token transfer of `amount` of mint A from `source` to the
/// pool, authorized by the grant vault.
fn transfer_a_ix(
    pooled: &Pooled,
    grant: &CallGranted,
    source: &Pubkey,
    amount: u64,
) -> Instruction {
    token_instruction::transfer_checked(
        &TOKEN_PROGRAM_ID,
        source,
        &pooled.pool.mint_a,
        &pooled.pool.pool_a,
        &grant.grant_vault,
        &[],
        amount,
        DECIMALS,
    )
    .expect("transfer instruction failed")
}

/// Returns the token account state at `address`.
fn token_account(svm: &LiteSVM, address: &Pubkey) -> TokenAccount {
    get_spl_account::<TokenAccount>(svm, address).expect("token account not found")
}

/// Asserts that the grant vault still holds [`FUNDS`] of mint A,
/// [`DEPOSIT`] of mint B and [`DEPOSIT`] lamports as a plain system
/// account, and that the grant has its whole cap.
fn assert_grant_untouched(svm: &LiteSVM, grant: &CallGranted) {
    assert_eq!(token_balance(svm, &grant.grant_vault_a), FUNDS);
    assert_eq!(token_balance(svm, &grant.grant_vault_b), DEPOSIT);
    let grant_vault = svm
        .get_account(&grant.grant_vault)
        .expect("grant vault not found");
    assert_eq!(grant_vault.owner, system_program::ID);
    assert!(grant_vault.data.is_empty());
    assert_eq!(grant_vault.lamports, DEPOSIT);
    assert_eq!(remaining(svm, &grant.grant), CAP);
}

/// Asserts that the grant is untouched and that the vault holds the rest of
/// [`DEPOSIT`] of mint A.
fn assert_call_refused(svm: &LiteSVM, pooled: &Pooled, grant: &CallGranted) {
    assert_grant_untouched(svm, grant);
    assert_eq!(token_balance(svm, &pooled.vault_a), DEPOSIT - FUNDS);
}

/// A called program cannot take more of the grant's mint than the per call cap.
#[test]
fn attack_call_take_more_beyond_per_call_cap() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let take = take_more_from_grant_vault(&pooled, &grant, PER_CALL_CAP / 2 + 1);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, take),
        CustodyError::PerCallCapExceeded,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), 0);
}

/// A called program cannot take more of the grant's mint than the remaining cap.
#[test]
fn attack_call_take_more_beyond_remaining() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    for _ in 0..2 {
        let take = take_more_from_grant_vault(&pooled, &grant, PER_CALL_CAP / 2);
        call(&mut svm, &pooled, &grant, take).expect("call within caps failed");
    }
    let take = take_more_from_grant_vault(&pooled, &grant, PER_CALL_CAP / 2);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, take),
        CustodyError::CapExceeded,
    );
    assert_eq!(
        token_balance(&svm, &grant.grant_vault_a),
        FUNDS - 2 * PER_CALL_CAP
    );
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), 2 * PER_CALL_CAP);
    assert_eq!(remaining(&svm, &grant.grant), CAP - 2 * PER_CALL_CAP);
}

/// A called program cannot take tokens of a mint other than the grant's.
#[test]
fn attack_call_steal_other() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let steal = steal_other_ix(
        &grant.grant_vault,
        &pooled.pool.mint_b,
        &grant.grant_vault_b,
        &pooled.pool.pool_b,
        1,
    );

    assert_custody_error(
        call(&mut svm, &pooled, &grant, steal),
        CustodyError::UnexpectedOutflow,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_b), POOL_LIQUIDITY);
}

/// A called program cannot make itself delegate of a grant vault token account.
#[test]
fn attack_call_approve_delegate() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let approve = approve_delegate_ix(&grant.grant_vault, &grant.grant_vault_a);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, approve),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(
        token_account(&svm, &grant.grant_vault_a).delegate,
        COption::None
    );
}

/// A called program cannot raise the allowance of an existing delegate.
#[test]
fn attack_call_reapprove_delegate_higher() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let approve = token_instruction::approve(
        &TOKEN_PROGRAM_ID,
        &grant.grant_vault_a,
        &pool_pda(),
        &grant.grant_vault,
        &[],
        PER_CALL_CAP,
    )
    .expect("approve instruction failed");
    let ix = device_call_ix(
        &pooled.fixture.owner.pubkey(),
        &pooled.fixture.address,
        grant.id,
        approve,
    );
    send(&mut svm, &[ix], &pooled.fixture.owner, &[]).expect("device approve failed");
    let reapprove = approve_delegate_ix(&grant.grant_vault, &grant.grant_vault_a);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, reapprove),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
    let account = token_account(&svm, &grant.grant_vault_a);
    assert_eq!(account.delegate, COption::Some(pool_pda()));
    assert_eq!(account.delegated_amount, PER_CALL_CAP);
}

/// A called program cannot take ownership of a grant vault token account.
#[test]
fn attack_call_set_owner() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let set_owner = set_owner_ix(&grant.grant_vault, &grant.grant_vault_a);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, set_owner),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(
        token_account(&svm, &grant.grant_vault_a).owner,
        grant.grant_vault
    );
}

/// A called program cannot make itself delegate of a grant vault Token-2022 account.
#[test]
fn attack_call_approve_delegate_token_2022() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let (_, grant_vault_2022) = deposit_token_2022(&mut svm, &grant.grant_vault, DEPOSIT);
    let approve = substitute(
        approve_delegate_ix(&grant.grant_vault, &grant_vault_2022),
        &TOKEN_PROGRAM_ID,
        &TOKEN_2022_PROGRAM_ID,
    );

    assert_custody_error(
        call(&mut svm, &pooled, &grant, approve),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
    let account = token_account(&svm, &grant_vault_2022);
    assert_eq!(account.delegate, COption::None);
    assert_eq!(account.amount, DEPOSIT);
}

/// A called program cannot set a close authority on a grant vault native account.
#[test]
fn attack_call_set_close_authority() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    create_native_mint(&mut svm);
    let grant_vault_native = create_ata(
        &mut svm,
        &pooled.fixture.owner,
        &native_mint::ID,
        &grant.grant_vault,
    );
    let lamports = balance(&svm, &grant_vault_native);
    let set_close_authority = set_close_authority_ix(&grant.grant_vault, &grant_vault_native);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, set_close_authority),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(
        token_account(&svm, &grant_vault_native).close_authority,
        COption::None
    );
    assert_eq!(balance(&svm, &grant_vault_native), lamports);
}

/// A called program cannot empty and close a grant vault token account.
#[test]
fn attack_call_close_user_account() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let close = close_user_account_ix(
        &grant.grant_vault,
        &pooled.pool.mint_a,
        &grant.grant_vault_a,
        &pooled.pool.pool_a,
    );

    assert_custody_error(
        call(&mut svm, &pooled, &grant, close),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), 0);
}

/// A called program cannot assign the grant vault to itself.
#[test]
fn attack_call_assign_user() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);

    assert_custody_error(
        call(
            &mut svm,
            &pooled,
            &grant,
            assign_user_ix(&grant.grant_vault),
        ),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
}

/// A called program cannot give the grant vault data.
#[test]
fn attack_call_allocate_user() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let allocate = allocate_user_ix(&grant.grant_vault, 8);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, allocate),
        CustodyError::VaultChanged,
    );
    assert_call_refused(&svm, &pooled, &grant);
}

/// A called program cannot take lamports from the grant vault.
#[test]
fn attack_call_drain_sol() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let thief = Pubkey::new_unique();
    let drain = drain_sol_ix(&grant.grant_vault, &thief, 1);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, drain),
        CustodyError::UnexpectedOutflow,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(balance(&svm, &thief), 0);
}

/// A called program cannot call back into the program to make a second call under the grant.
#[test]
fn attack_call_reenter() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let inner = call_with_grant_ix(
        &grant.grantee.pubkey(),
        &pooled.fixture.address,
        grant.id,
        take_more_from_grant_vault(&pooled, &grant, PER_CALL_CAP / 2),
    );
    let reenter = reenter_ix(&grant.grant_vault, inner);

    assert_transaction_error(
        call(&mut svm, &pooled, &grant, reenter),
        TransactionError::InstructionError(0, InstructionError::ReentrancyNotAllowed),
    );
    assert_call_refused(&svm, &pooled, &grant);
}

/// A grant vault token account passed as not writable cannot be moved by the called program.
#[test]
fn attack_call_readonly_token_account() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let mut transfer = token_instruction::transfer_checked(
        &TOKEN_PROGRAM_ID,
        &grant.grant_vault_b,
        &pooled.pool.mint_b,
        &pooled.pool.pool_b,
        &grant.grant_vault,
        &[],
        DEPOSIT,
        DECIMALS,
    )
    .expect("transfer instruction failed");
    transfer.accounts[0].is_writable = false;

    assert_transaction_error(
        call(&mut svm, &pooled, &grant, forward_ix(transfer)),
        TransactionError::InstructionError(0, InstructionError::ReadonlyDataModified),
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_b), POOL_LIQUIDITY);
}

/// A swap at the worst rate, paying nothing back, loses at most the grant's cap.
#[test]
fn attack_call_terrible_rate_loses_at_most_cap() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    for amount in [
        PER_CALL_CAP / 2,
        PER_CALL_CAP / 2,
        (CAP - 2 * PER_CALL_CAP) / 2,
    ] {
        let take = take_more_from_grant_vault(&pooled, &grant, amount);
        call(&mut svm, &pooled, &grant, take).expect("call within caps failed");
    }
    let take = take_more_from_grant_vault(&pooled, &grant, 1);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, take),
        CustodyError::CapExceeded,
    );
    assert_eq!(token_balance(&svm, &grant.grant_vault_a), FUNDS - CAP);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), CAP);
    assert_eq!(token_balance(&svm, &grant.grant_vault_b), DEPOSIT);
    assert_eq!(token_balance(&svm, &pooled.vault_a), DEPOSIT - FUNDS);
    assert_eq!(remaining(&svm, &grant.grant), 0);
}

/// A called program cannot use the grant vault signature on the vault or another grant vault.
#[test]
fn attack_call_take_from_vault_or_other_grant_vault() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let other = call_grant(&mut svm, &pooled, 1);

    for source in [pooled.vault_a, other.grant_vault_a] {
        let take = take_more_ix(
            &grant.grant_vault,
            &pooled.pool.mint_a,
            &source,
            &pooled.pool.pool_a,
            1,
        );
        assert_token_error(
            call(&mut svm, &pooled, &grant, take),
            TokenError::OwnerMismatch,
        );
    }
    assert_grant_untouched(&svm, &grant);
    assert_grant_untouched(&svm, &other);
    assert_eq!(token_balance(&svm, &pooled.vault_a), DEPOSIT - 2 * FUNDS);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), 0);
}

/// A router forwarding the grant vault signature reaches neither the vault nor another grant vault.
#[test]
fn attack_call_router_forward_reaches_only_grant_vault() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let other = call_grant(&mut svm, &pooled, 1);

    for source in [pooled.vault_a, other.grant_vault_a] {
        let transfer = transfer_a_ix(&pooled, &grant, &source, 1);
        assert_token_error(
            call(&mut svm, &pooled, &grant, forward_ix(transfer)),
            TokenError::OwnerMismatch,
        );
    }
    assert_grant_untouched(&svm, &grant);
    assert_grant_untouched(&svm, &other);
    assert_eq!(token_balance(&svm, &pooled.vault_a), DEPOSIT - 2 * FUNDS);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), 0);
}

/// A router forwarding to the token program is held to the grant's caps.
#[test]
fn attack_call_router_forward_bounded_by_caps() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let transfer = transfer_a_ix(&pooled, &grant, &grant.grant_vault_a, FUNDS);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, forward_ix(transfer)),
        CustodyError::PerCallCapExceeded,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(token_balance(&svm, &pooled.pool.pool_a), 0);
}

/// A called program cannot withdraw the excess lamports of a grant vault Token-2022 account.
#[test]
fn attack_call_withdraw_excess_lamports_token_2022() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let (_, grant_vault_2022) = deposit_token_2022(&mut svm, &grant.grant_vault, DEPOSIT);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &grant_vault_2022, DEPOSIT);
    let lamports = balance(&svm, &grant_vault_2022);
    let thief = Pubkey::new_unique();
    let withdraw = withdraw_excess_lamports_ix(&grant.grant_vault, &grant_vault_2022, &thief);

    assert_custody_error(
        call(&mut svm, &pooled, &grant, withdraw),
        CustodyError::UnexpectedOutflow,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(balance(&svm, &grant_vault_2022), lamports);
    assert_eq!(token_balance(&svm, &grant_vault_2022), DEPOSIT);
    assert_eq!(balance(&svm, &thief), 0);
}

/// A called program cannot sync the excess lamports of a grant vault native account into tokens.
#[test]
fn attack_call_sync_native_excess_lamports() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    create_native_mint(&mut svm);
    let grant_vault_native = create_ata(
        &mut svm,
        &pooled.fixture.owner,
        &native_mint::ID,
        &grant.grant_vault,
    );
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &grant_vault_native, DEPOSIT);
    let lamports = balance(&svm, &grant_vault_native);

    assert_custody_error(
        call(
            &mut svm,
            &pooled,
            &grant,
            sync_native_ix(&grant_vault_native),
        ),
        CustodyError::UnexpectedOutflow,
    );
    assert_call_refused(&svm, &pooled, &grant);
    assert_eq!(balance(&svm, &grant_vault_native), lamports);
    assert_eq!(token_balance(&svm, &grant_vault_native), 0);
}

/// A call cannot withdraw, deactivate, delegate or reauthorize a stake account of the vault.
#[test]
fn attack_call_cannot_touch_vault_stake() {
    let mut svm = setup_with_test_dex();
    let (pooled, grant) = call_granted(&mut svm);
    let owner = &pooled.fixture.owner;
    let address = pooled.fixture.address;
    let vault = pooled.fixture.vault;
    transfer_sol(&mut svm, owner, &vault, 2 * DEPOSIT);
    let vote = create_vote_account(&mut svm);
    let stake = stake_pda(&address, 0);
    let staked = stake_sol_ix(&owner.pubkey(), &address, 0, &vote, DEPOSIT);
    send(&mut svm, &[staked], owner, &[]).expect("stake_sol failed");
    let deactivate = deactivate_stake_ix(&owner.pubkey(), &address, 0);
    send(&mut svm, &[deactivate], owner, &[]).expect("deactivate_stake failed");
    next_epoch(&mut svm);
    let before = svm.get_account(&stake);
    let lamports = balance(&svm, &stake);
    let thief = Pubkey::new_unique();

    for authority in [vault, grant.grant_vault] {
        let attempts = [
            stake_instruction::withdraw(&stake, &authority, &thief, lamports, None),
            stake_instruction::authorize(
                &stake,
                &authority,
                &thief,
                StakeAuthorize::Withdrawer,
                None,
            ),
            stake_instruction::authorize(&stake, &authority, &thief, StakeAuthorize::Staker, None),
            stake_instruction::delegate_stake(&stake, &authority, &vote),
            stake_instruction::deactivate_stake(&stake, &authority),
        ];
        for inner in attempts {
            let forward = forward_ix(without_signer(inner, &vault));
            assert_transaction_error(
                call(&mut svm, &pooled, &grant, forward),
                TransactionError::InstructionError(0, InstructionError::MissingRequiredSignature),
            );
        }
    }
    assert_eq!(svm.get_account(&stake), before);
    assert_grant_untouched(&svm, &grant);
    assert_eq!(balance(&svm, &thief), 0);
}
