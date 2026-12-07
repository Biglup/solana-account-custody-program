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

//! Tests for grantees spending SOL, SPL Token and Token-2022 tokens from an
//! account vault.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{CustodyError, Grant, IssueGrantParams};
use anchor_lang::{error::ErrorCode, prelude::Pubkey, solana_program::instruction::Instruction};
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use spl_transfer_hook_interface::error::TransferHookError;
use test_hook::HookError;

/// Lamports or tokens deposited to the vault before each spend.
const DEPOSIT: u64 = 1_000_000_000;

/// Per call cap of the test grants.
const PER_CALL_CAP: u64 = 100_000_000;

/// Total cap of the test grants.
const CAP: u64 = 250_000_000;

/// Transfer fee of the transfer fee mints, one percent.
const FEE_BASIS_POINTS: u16 = 100;

/// Seconds between issuance and the expiry of the test grants.
const LIFETIME: i64 = 3_600;

/// Seconds after which the caps of the refilling test grants refill.
const PERIOD: i64 = 600;

/// An account with funds in its vault and a grant to an agent key.
struct Granted {
    /// The account and its devices.
    fixture: Fixture,
    /// Key allowed to spend under the grant.
    grantee: Keypair,
    /// Address of the grant.
    grant: Pubkey,
}

/// Issues grant 0 of `fixture` for `mint` to a new grantee, allowing
/// `recipients`, with a cap that refills every `period` seconds.
fn issue_to_grantee(
    svm: &mut LiteSVM,
    fixture: Fixture,
    mint: Option<Pubkey>,
    recipients: Vec<Pubkey>,
    period: i64,
) -> Granted {
    let grantee = funded_keypair(svm);
    let params = IssueGrantParams {
        grantee: grantee.pubkey(),
        mint,
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period,
        expires_at: now(svm) + LIFETIME,
        recipients,
        programs: vec![],
    };
    let grant = issue_grant(svm, &fixture.owner, &fixture.address, 0, params);
    Granted {
        fixture,
        grantee,
        grant,
    }
}

/// Creates an account holding [`DEPOSIT`] lamports and a SOL grant allowing `recipients`.
fn sol_grant(svm: &mut LiteSVM, recipients: Vec<Pubkey>) -> Granted {
    sol_grant_with_period(svm, recipients, 0)
}

/// Creates an account holding [`DEPOSIT`] lamports and a SOL grant allowing
/// `recipients`, with a cap that refills every `period` seconds.
fn sol_grant_with_period(svm: &mut LiteSVM, recipients: Vec<Pubkey>, period: i64) -> Granted {
    let fixture = account_with_two_devices(svm);
    let depositor = funded_keypair(svm);
    transfer_sol(svm, &depositor, &fixture.vault, DEPOSIT);
    issue_to_grantee(svm, fixture, None, recipients, period)
}

/// An account holding tokens and a grant for their mint.
struct TokenGranted {
    /// The account, its grantee and grant.
    granted: Granted,
    /// Mint of the granted token.
    mint: Pubkey,
    /// Vault token account holding [`DEPOSIT`] tokens.
    vault_ata: Pubkey,
}

/// Creates an account holding [`DEPOSIT`] tokens and a grant for their mint allowing `recipients`.
fn token_grant(svm: &mut LiteSVM, recipients: Vec<Pubkey>) -> TokenGranted {
    token_grant_with_period(svm, recipients, 0)
}

/// Creates an account holding [`DEPOSIT`] tokens and a grant for their mint
/// allowing `recipients`, with a cap that refills every `period` seconds.
fn token_grant_with_period(
    svm: &mut LiteSVM,
    recipients: Vec<Pubkey>,
    period: i64,
) -> TokenGranted {
    let fixture = account_with_two_devices(svm);
    let (mint, vault_ata) = deposit_tokens(svm, &fixture.vault, DEPOSIT);
    let granted = issue_to_grantee(svm, fixture, Some(mint), recipients, period);
    TokenGranted {
        granted,
        mint,
        vault_ata,
    }
}

/// Sends a `spend_sol` of `amount` to `destination` signed by the grantee.
fn spend_sol(
    svm: &mut LiteSVM,
    granted: &Granted,
    destination: &Pubkey,
    amount: u64,
) -> TransactionResult {
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        destination,
        amount,
    );
    send(svm, &[ix], &granted.grantee, &[])
}

/// Creates an account whose vault `deposit` fills with tokens of a new
/// mint, and a grant for that mint allowing any recipient.
fn token_grant_with(
    svm: &mut LiteSVM,
    deposit: impl FnOnce(&mut LiteSVM, &Pubkey) -> (Pubkey, Pubkey),
) -> TokenGranted {
    let fixture = account_with_two_devices(svm);
    let (mint, vault_ata) = deposit(svm, &fixture.vault);
    let granted = issue_to_grantee(svm, fixture, Some(mint), vec![], 0);
    TokenGranted {
        granted,
        mint,
        vault_ata,
    }
}

/// Builds a `spend_token` of `amount` to `destination` signed by the
/// grantee, under the token program of the mint.
fn token_spend_ix(
    svm: &LiteSVM,
    token: &TokenGranted,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    spend_token_ix(
        &token.granted.grantee.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
        &token.mint,
        &token.vault_ata,
        destination,
        &token_program_of(svm, &token.mint),
        amount,
    )
}

/// Sends a `spend_token` of `amount` to `destination` signed by the grantee.
fn spend_token(
    svm: &mut LiteSVM,
    token: &TokenGranted,
    destination: &Pubkey,
    amount: u64,
) -> TransactionResult {
    let ix = token_spend_ix(svm, token, destination, amount);
    send(svm, &[ix], &token.granted.grantee, &[])
}

/// Returns the remaining cap of `grant`.
fn remaining(svm: &LiteSVM, grant: &Pubkey) -> u64 {
    fetch::<Grant>(svm, grant).remaining
}

/// Spends the whole cap of a SOL grant to `destination` in three spends.
fn spend_whole_sol_cap(svm: &mut LiteSVM, granted: &Granted, destination: &Pubkey) {
    spend_sol(svm, granted, destination, PER_CALL_CAP).expect("first spend failed");
    spend_sol(svm, granted, destination, PER_CALL_CAP).expect("second spend failed");
    spend_sol(svm, granted, destination, CAP - 2 * PER_CALL_CAP).expect("last spend failed");
}

#[test]
fn grantee_spends_sol() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let destination = Pubkey::new_unique();

    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("spend_sol failed");

    assert_eq!(balance(&svm, &destination), PER_CALL_CAP);
    assert_eq!(
        balance(&svm, &granted.fixture.vault),
        DEPOSIT - PER_CALL_CAP
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP - PER_CALL_CAP);
}

#[test]
fn separate_fee_payer_pays_for_grantee() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let payer = funded_keypair(&mut svm);
    let destination = Pubkey::new_unique();
    let grantee_balance = balance(&svm, &granted.grantee.pubkey());
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &destination,
        PER_CALL_CAP,
    );

    send(&mut svm, &[ix], &payer, &[&granted.grantee]).expect("spend_sol failed");

    assert_eq!(balance(&svm, &destination), PER_CALL_CAP);
    assert_eq!(balance(&svm, &granted.grantee.pubkey()), grantee_balance);
}

#[test]
fn spends_whole_sol_cap_over_several_calls() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let destination = Pubkey::new_unique();

    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("first spend failed");
    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("second spend failed");
    spend_sol(&mut svm, &granted, &destination, CAP - 2 * PER_CALL_CAP).expect("last spend failed");

    assert_eq!(balance(&svm, &destination), CAP);
    assert_eq!(remaining(&svm, &granted.grant), 0);
    assert_custody_error(
        spend_sol(&mut svm, &granted, &destination, 1),
        CustodyError::CapExceeded,
    );
}

#[test]
fn rejects_sol_amount_over_remaining() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let destination = Pubkey::new_unique();
    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("first spend failed");
    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("second spend failed");

    assert_custody_error(
        spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP),
        CustodyError::CapExceeded,
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP - 2 * PER_CALL_CAP);
}

#[test]
fn rejects_zero_sol_amount() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);

    assert_custody_error(
        spend_sol(&mut svm, &granted, &Pubkey::new_unique(), 0),
        CustodyError::ZeroAmount,
    );
}

#[test]
fn rejects_sol_amount_over_per_call_cap() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);

    assert_custody_error(
        spend_sol(&mut svm, &granted, &Pubkey::new_unique(), PER_CALL_CAP + 1),
        CustodyError::PerCallCapExceeded,
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

#[test]
fn rejects_stranger_spending_sol() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let stranger = funded_keypair(&mut svm);
    let ix = spend_sol_ix(
        &stranger.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &stranger.pubkey(),
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotGrantee,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
}

#[test]
fn rejects_device_spending_under_grant() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let device = &granted.fixture.second_device;
    let ix = spend_sol_ix(
        &device.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &device.pubkey(),
        PER_CALL_CAP,
    );

    assert_custody_error(send(&mut svm, &[ix], device, &[]), CustodyError::NotGrantee);
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

#[test]
fn spends_at_expiry() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let expires_at = fetch::<Grant>(&svm, &granted.grant).expires_at;
    warp_to(&mut svm, expires_at);

    spend_sol(&mut svm, &granted, &Pubkey::new_unique(), PER_CALL_CAP).expect("spend_sol failed");
}

#[test]
fn rejects_expired_grant() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let expires_at = fetch::<Grant>(&svm, &granted.grant).expires_at;
    warp_to(&mut svm, expires_at + 1);

    assert_custody_error(
        spend_sol(&mut svm, &granted, &Pubkey::new_unique(), PER_CALL_CAP),
        CustodyError::GrantExpired,
    );
}

#[test]
fn rejects_grant_after_revoke_all_grants() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let owner = &granted.fixture.owner;
    let ix = revoke_all_grants_ix(&owner.pubkey(), &granted.fixture.address);
    send(&mut svm, &[ix], owner, &[]).expect("revoke_all_grants failed");

    assert_custody_error(
        spend_sol(&mut svm, &granted, &Pubkey::new_unique(), PER_CALL_CAP),
        CustodyError::GrantDead,
    );
}

#[test]
fn rejects_closed_grant() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let owner = &granted.fixture.owner;
    let ix = close_grant_ix(&owner.pubkey(), &granted.fixture.address, &granted.grant);
    send(&mut svm, &[ix], owner, &[]).expect("close_grant failed");

    assert_anchor_error(
        spend_sol(&mut svm, &granted, &Pubkey::new_unique(), PER_CALL_CAP),
        ErrorCode::AccountNotInitialized,
    );
}

#[test]
fn rejects_grant_of_another_account() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let other = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &other.vault, DEPOSIT);
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &other.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::ConstraintHasOne,
    );
    assert_eq!(balance(&svm, &other.vault), DEPOSIT);
}

#[test]
fn spends_sol_to_listed_recipient() {
    let mut svm = setup();
    let recipient = Pubkey::new_unique();
    let granted = sol_grant(&mut svm, vec![Pubkey::new_unique(), recipient]);

    spend_sol(&mut svm, &granted, &recipient, PER_CALL_CAP).expect("spend_sol failed");

    assert_eq!(balance(&svm, &recipient), PER_CALL_CAP);
}

#[test]
fn rejects_sol_recipient_not_listed() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![Pubkey::new_unique()]);

    assert_custody_error(
        spend_sol(&mut svm, &granted, &Pubkey::new_unique(), PER_CALL_CAP),
        CustodyError::RecipientNotAllowed,
    );
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

#[test]
fn rejects_token_grant_spent_as_sol() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &token.granted.fixture.vault, DEPOSIT);

    assert_custody_error(
        spend_sol(
            &mut svm,
            &token.granted,
            &Pubkey::new_unique(),
            PER_CALL_CAP,
        ),
        CustodyError::WrongAsset,
    );
}

#[test]
fn grantee_spends_tokens() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("spend_token failed");

    assert_eq!(token_balance(&svm, &destination), PER_CALL_CAP);
    assert_eq!(
        token_balance(&svm, &token.vault_ata),
        DEPOSIT - PER_CALL_CAP
    );
    assert_eq!(remaining(&svm, &token.granted.grant), CAP - PER_CALL_CAP);
}

#[test]
fn spends_whole_token_cap_over_several_calls() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("first spend failed");
    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("second spend failed");
    spend_token(&mut svm, &token, &destination, CAP - 2 * PER_CALL_CAP).expect("last spend failed");

    assert_eq!(token_balance(&svm, &destination), CAP);
    assert_eq!(remaining(&svm, &token.granted.grant), 0);
    assert_custody_error(
        spend_token(&mut svm, &token, &destination, 1),
        CustodyError::CapExceeded,
    );
}

#[test]
fn rejects_zero_token_amount() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    assert_custody_error(
        spend_token(&mut svm, &token, &destination, 0),
        CustodyError::ZeroAmount,
    );
}

#[test]
fn rejects_token_amount_over_per_call_cap() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    assert_custody_error(
        spend_token(&mut svm, &token, &destination, PER_CALL_CAP + 1),
        CustodyError::PerCallCapExceeded,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

#[test]
fn rejects_stranger_spending_tokens() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let stranger = funded_keypair(&mut svm);
    let destination = create_ata(&mut svm, &stranger, &token.mint, &stranger.pubkey());
    let ix = spend_token_ix(
        &stranger.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
        &token.mint,
        &token.vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotGrantee,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

#[test]
fn rejects_expired_token_grant() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    let expires_at = fetch::<Grant>(&svm, &token.granted.grant).expires_at;
    warp_to(&mut svm, expires_at + 1);

    assert_custody_error(
        spend_token(&mut svm, &token, &destination, PER_CALL_CAP),
        CustodyError::GrantExpired,
    );
}

#[test]
fn rejects_token_grant_after_revoke_all_grants() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    let ix = revoke_all_grants_ix(&owner.pubkey(), &token.granted.fixture.address);
    send(&mut svm, &[ix], owner, &[]).expect("revoke_all_grants failed");

    assert_custody_error(
        spend_token(&mut svm, &token, &destination, PER_CALL_CAP),
        CustodyError::GrantDead,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

#[test]
fn rejects_sol_grant_spent_as_tokens() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let (mint, vault_ata) = deposit_tokens(&mut svm, &granted.fixture.vault, DEPOSIT);
    let destination = create_ata(
        &mut svm,
        &granted.fixture.owner,
        &mint,
        &Pubkey::new_unique(),
    );
    let ix = spend_token_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &mint,
        &vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        CustodyError::WrongAsset,
    );
    assert_eq!(token_balance(&svm, &vault_ata), DEPOSIT);
}

#[test]
fn rejects_token_grant_for_another_mint() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let vault = token.granted.fixture.vault;
    let (other_mint, other_vault_ata) = deposit_tokens(&mut svm, &vault, DEPOSIT);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &other_mint, &Pubkey::new_unique());
    let ix = spend_token_ix(
        &token.granted.grantee.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
        &other_mint,
        &other_vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &token.granted.grantee, &[]),
        CustodyError::WrongAsset,
    );
    assert_eq!(token_balance(&svm, &other_vault_ata), DEPOSIT);
}

#[test]
fn rejects_source_of_another_vault() {
    let mut svm = setup();
    let other = account_with_two_devices(&mut svm);
    let (mint, other_vault_ata) = deposit_tokens(&mut svm, &other.vault, DEPOSIT);
    let fixture = account_with_two_devices(&mut svm);
    let granted = issue_to_grantee(&mut svm, fixture, Some(mint), vec![], 0);
    let destination = create_ata(
        &mut svm,
        &granted.fixture.owner,
        &mint,
        &granted.grantee.pubkey(),
    );
    let ix = spend_token_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &mint,
        &other_vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        ErrorCode::ConstraintTokenOwner,
    );
    assert_eq!(token_balance(&svm, &other_vault_ata), DEPOSIT);
}

#[test]
fn rejects_token_destination_of_another_mint() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let vault = token.granted.fixture.vault;
    let (other_mint, _) = deposit_tokens(&mut svm, &vault, DEPOSIT);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &other_mint, &Pubkey::new_unique());

    assert_custody_error(
        spend_token(&mut svm, &token, &destination, PER_CALL_CAP),
        CustodyError::WrongMint,
    );
}

#[test]
fn spends_tokens_to_listed_recipient() {
    let mut svm = setup();
    let recipient = Pubkey::new_unique();
    let token = token_grant(&mut svm, vec![recipient]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &recipient);

    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("spend_token failed");

    assert_eq!(token_balance(&svm, &destination), PER_CALL_CAP);
}

#[test]
fn rejects_token_recipient_not_listed() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![Pubkey::new_unique()]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    assert_custody_error(
        spend_token(&mut svm, &token, &destination, PER_CALL_CAP),
        CustodyError::RecipientNotAllowed,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
}

#[test]
fn rejects_sol_destination_owned_by_another_program() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let destination = granted.fixture.address;
    let destination_before = balance(&svm, &destination);

    assert_anchor_error(
        spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP),
        ErrorCode::AccountNotSystemOwned,
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
    assert_eq!(balance(&svm, &destination), destination_before);
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

#[test]
fn spends_token_2022() {
    let mut svm = setup();
    let token = token_grant_with(&mut svm, |svm, vault| {
        deposit_token_2022(svm, vault, DEPOSIT)
    });
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("spend_token failed");

    assert_eq!(
        token_balance(&svm, &token.vault_ata),
        DEPOSIT - PER_CALL_CAP
    );
    assert_eq!(token_balance(&svm, &destination), PER_CALL_CAP);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP - PER_CALL_CAP);
}

#[test]
fn transfer_fee_counts_against_cap_before_fee() {
    let mut svm = setup();
    let fee = MintExtension::TransferFee {
        basis_points: FEE_BASIS_POINTS,
        maximum_fee: u64::MAX,
    };
    let token = token_grant_with(&mut svm, |svm, vault| {
        deposit_extension_tokens(svm, vault, fee, DEPOSIT)
    });
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("spend_token failed");

    assert_eq!(
        token_balance(&svm, &token.vault_ata),
        DEPOSIT - PER_CALL_CAP
    );
    assert_eq!(
        token_balance(&svm, &destination),
        PER_CALL_CAP - PER_CALL_CAP / 100
    );
    assert_eq!(remaining(&svm, &token.granted.grant), CAP - PER_CALL_CAP);
}

#[test]
fn spends_through_accepting_transfer_hook() {
    let mut svm = setup_with_test_hook();
    let token = token_grant_with(&mut svm, |svm, vault| {
        deposit_hooked_tokens(svm, vault, HookMode::Count, DEPOSIT)
    });
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    let ix = token_spend_ix(&svm, &token, &destination, PER_CALL_CAP);

    send(
        &mut svm,
        &[with_hook_accounts(ix, &token.mint)],
        &token.granted.grantee,
        &[],
    )
    .expect("spend_token failed");

    assert_eq!(token_balance(&svm, &destination), PER_CALL_CAP);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP - PER_CALL_CAP);
    let counter = hook_counter(&svm, &token.mint);
    assert_eq!(counter.transfers, 1);
    assert_eq!(counter.amount, PER_CALL_CAP);
}

#[test]
fn rejecting_transfer_hook_blocks_spend() {
    let mut svm = setup_with_test_hook();
    let token = token_grant_with(&mut svm, |svm, vault| {
        deposit_hooked_tokens(svm, vault, HookMode::Reject, DEPOSIT)
    });
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    let ix = token_spend_ix(&svm, &token, &destination, PER_CALL_CAP);

    assert_hook_error(
        send(
            &mut svm,
            &[with_hook_accounts(ix, &token.mint)],
            &token.granted.grantee,
            &[],
        ),
        HookError::Rejected,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &destination), 0);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP);
}

#[test]
fn rejects_hooked_spend_without_hook_accounts() {
    let mut svm = setup_with_test_hook();
    let token = token_grant_with(&mut svm, |svm, vault| {
        deposit_hooked_tokens(svm, vault, HookMode::Count, DEPOSIT)
    });
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());

    assert_transfer_hook_error(
        spend_token(&mut svm, &token, &destination, PER_CALL_CAP),
        TransferHookError::IncorrectAccount,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &destination), 0);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP);
    assert_eq!(hook_counter(&svm, &token.mint).transfers, 0);
}

#[test]
fn rejects_token_2022_mint_under_spl_token_program() {
    let mut svm = setup();
    let token = token_grant_with(&mut svm, |svm, vault| {
        deposit_token_2022(svm, vault, DEPOSIT)
    });
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    let ix = spend_token_ix(
        &token.granted.grantee.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
        &token.mint,
        &token.vault_ata,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &token.granted.grantee, &[]),
        ErrorCode::ConstraintAssociatedTokenTokenProgram,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &destination), 0);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP);
}

#[test]
fn rejects_spl_token_mint_under_token_2022_program() {
    let mut svm = setup();
    let token = token_grant(&mut svm, vec![]);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    let ix = spend_token_ix(
        &token.granted.grantee.pubkey(),
        &token.granted.fixture.address,
        &token.granted.grant,
        &token.mint,
        &token.vault_ata,
        &destination,
        &TOKEN_2022_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &token.granted.grantee, &[]),
        ErrorCode::ConstraintAssociatedTokenTokenProgram,
    );
    assert_eq!(token_balance(&svm, &token.vault_ata), DEPOSIT);
    assert_eq!(token_balance(&svm, &destination), 0);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP);
}

#[test]
fn rejects_sol_spend_leaving_vault_below_rent_exemption() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, PER_CALL_CAP + 1);
    let granted = issue_to_grantee(&mut svm, fixture, None, vec![], 0);
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &granted.grantee.pubkey(),
        PER_CALL_CAP,
    );
    let account_index = account_index(
        std::slice::from_ref(&ix),
        &granted.grantee.pubkey(),
        &granted.fixture.vault,
    );

    assert_transaction_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        TransactionError::InsufficientFundsForRent { account_index },
    );
    assert_eq!(balance(&svm, &granted.fixture.vault), PER_CALL_CAP + 1);
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

#[test]
fn rejects_sol_spend_below_rent_exemption_to_new_address() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let destination = Pubkey::new_unique();
    let amount = svm.minimum_balance_for_rent_exemption(0) - 1;
    let ix = spend_sol_ix(
        &granted.grantee.pubkey(),
        &granted.fixture.address,
        &granted.grant,
        &destination,
        amount,
    );
    let account_index = account_index(
        std::slice::from_ref(&ix),
        &granted.grantee.pubkey(),
        &destination,
    );

    assert_transaction_error(
        send(&mut svm, &[ix], &granted.grantee, &[]),
        TransactionError::InsufficientFundsForRent { account_index },
    );
    assert_eq!(balance(&svm, &destination), 0);
    assert_eq!(balance(&svm, &granted.fixture.vault), DEPOSIT);
    assert_eq!(remaining(&svm, &granted.grant), CAP);
}

#[test]
fn refills_sol_cap_after_period() {
    let mut svm = setup();
    let granted = sol_grant_with_period(&mut svm, vec![], PERIOD);
    let issued_at = now(&svm);
    let destination = Pubkey::new_unique();
    spend_whole_sol_cap(&mut svm, &granted, &destination);
    warp_to(&mut svm, issued_at + PERIOD);

    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("spend_sol failed");

    let grant: Grant = fetch(&svm, &granted.grant);
    assert_eq!(grant.remaining, CAP - PER_CALL_CAP);
    assert_eq!(grant.last_reset, issued_at + PERIOD);
    assert_eq!(balance(&svm, &destination), CAP + PER_CALL_CAP);
}

#[test]
fn rejects_sol_spend_before_period_ends() {
    let mut svm = setup();
    let granted = sol_grant_with_period(&mut svm, vec![], PERIOD);
    let issued_at = now(&svm);
    let destination = Pubkey::new_unique();
    spend_whole_sol_cap(&mut svm, &granted, &destination);
    warp_to(&mut svm, issued_at + PERIOD - 1);

    assert_custody_error(
        spend_sol(&mut svm, &granted, &destination, 1),
        CustodyError::CapExceeded,
    );
    let grant: Grant = fetch(&svm, &granted.grant);
    assert_eq!((grant.remaining, grant.last_reset), (0, issued_at));
}

#[test]
fn refills_once_after_skipped_periods() {
    let mut svm = setup();
    let granted = sol_grant_with_period(&mut svm, vec![], PERIOD);
    let issued_at = now(&svm);
    let destination = Pubkey::new_unique();
    spend_whole_sol_cap(&mut svm, &granted, &destination);
    warp_to(&mut svm, issued_at + 3 * PERIOD + PERIOD / 2);

    spend_sol(&mut svm, &granted, &destination, PER_CALL_CAP).expect("spend_sol failed");

    let grant: Grant = fetch(&svm, &granted.grant);
    assert_eq!(grant.remaining, CAP - PER_CALL_CAP);
    assert_eq!(grant.last_reset, issued_at + 3 * PERIOD);
}

#[test]
fn grant_without_period_never_refills() {
    let mut svm = setup();
    let granted = sol_grant(&mut svm, vec![]);
    let issued_at = now(&svm);
    let destination = Pubkey::new_unique();
    spend_whole_sol_cap(&mut svm, &granted, &destination);
    warp_to(&mut svm, issued_at + LIFETIME);

    assert_custody_error(
        spend_sol(&mut svm, &granted, &destination, 1),
        CustodyError::CapExceeded,
    );
    assert_eq!(fetch::<Grant>(&svm, &granted.grant).last_reset, issued_at);
}

#[test]
fn refills_token_cap_after_period() {
    let mut svm = setup();
    let token = token_grant_with_period(&mut svm, vec![], PERIOD);
    let issued_at = now(&svm);
    let owner = &token.granted.fixture.owner;
    let destination = create_ata(&mut svm, owner, &token.mint, &Pubkey::new_unique());
    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("first spend failed");
    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("second spend failed");
    spend_token(&mut svm, &token, &destination, CAP - 2 * PER_CALL_CAP).expect("last spend failed");
    warp_to(&mut svm, issued_at + PERIOD - 1);
    assert_custody_error(
        spend_token(&mut svm, &token, &destination, 1),
        CustodyError::CapExceeded,
    );
    warp_to(&mut svm, issued_at + PERIOD);

    spend_token(&mut svm, &token, &destination, PER_CALL_CAP).expect("spend_token failed");

    assert_eq!(token_balance(&svm, &destination), CAP + PER_CALL_CAP);
    assert_eq!(remaining(&svm, &token.granted.grant), CAP - PER_CALL_CAP);
}
