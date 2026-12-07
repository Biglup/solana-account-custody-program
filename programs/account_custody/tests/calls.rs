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

//! Tests for call grants and their grant vaults.
//!
//! Devices fund a grant vault from the account vault, the grantee calls the
//! test exchange with the grant vault as signer, and devices unwind and
//! sweep the grant vault back. Most calls are the honest swap of mint A
//! from the grant vault for mint B paid back to the grant vault.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{CustodyError, Grant, IssueGrantParams, RenewGrantParams};
use anchor_lang::{
    error::ErrorCode,
    prelude::Pubkey,
    solana_program::instruction::{error::InstructionError, Instruction},
};
use anchor_spl::{
    associated_token::{
        get_associated_token_address, get_associated_token_address_with_program_id,
    },
    token_2022::spl_token_2022::error::TokenError,
};
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use test_dex::{Position, ID as TEST_DEX_ID, RATE};
use test_hook::HookError;

/// Tokens of mint A deposited to the account vault.
const DEPOSIT: u64 = 1_000_000;

/// Tokens of mint A moved to each grant vault by `fund_grant`.
const FUNDS: u64 = 10_000;

/// Per call cap of the test grants.
const PER_CALL_CAP: u64 = 1_000;

/// Total cap of the test grants.
const CAP: u64 = 2_500;

/// Transfer fee of the transfer fee mints, one percent.
const FEE_BASIS_POINTS: u16 = 100;

/// Seconds between issuance and the expiry of the test grants.
const LIFETIME: i64 = 3_600;

/// Seconds after which the caps of the refilling test grants refill.
const PERIOD: i64 = 600;

/// An account holding mint A next to the test exchange pool.
struct Holder {
    /// The account and its devices.
    fixture: Fixture,
    /// The test exchange pool.
    pool: Pool,
    /// Vault token account of mint A, holding what is not funded to grants.
    vault_a: Pubkey,
    /// Vault token account of mint B, empty.
    vault_b: Pubkey,
}

/// A grant of mint A to an agent key, with its funded grant vault.
struct CallGrant {
    /// Grant id within the account.
    id: u64,
    /// Key allowed to call under the grant.
    grantee: Keypair,
    /// Address of the grant.
    grant: Pubkey,
    /// Grant vault of the grant.
    grant_vault: Pubkey,
    /// Grant vault token account of mint A, holding [`FUNDS`].
    grant_vault_a: Pubkey,
    /// Grant vault token account of mint B, empty.
    grant_vault_b: Pubkey,
}

/// Creates a pool of `token_program` mints and an account holding
/// [`DEPOSIT`] of mint A and an empty token account of mint B.
fn holder(svm: &mut LiteSVM, token_program: &Pubkey) -> Holder {
    let pool = create_pool(svm, token_program);
    let fixture = account_with_two_devices(svm);
    let vault_a = create_ata(svm, &fixture.owner, &pool.mint_a, &fixture.vault);
    let vault_b = create_ata(svm, &fixture.owner, &pool.mint_b, &fixture.vault);
    mint_to(
        svm,
        &fixture.owner,
        &pool.mint_a,
        &pool.issuer,
        &vault_a,
        DEPOSIT,
    );
    Holder {
        fixture,
        pool,
        vault_a,
        vault_b,
    }
}

/// Returns the terms of a grant of mint A of `holder` to `grantee`,
/// allowing calls to `programs`.
fn call_params(
    svm: &LiteSVM,
    holder: &Holder,
    grantee: &Pubkey,
    programs: Vec<Pubkey>,
) -> IssueGrantParams {
    IssueGrantParams {
        grantee: *grantee,
        mint: Some(holder.pool.mint_a),
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs,
    }
}

/// Issues grant `id` of mint A allowing calls to `programs` and creates the
/// empty token account of mint B of its grant vault, without funding it.
fn unfunded_grant(svm: &mut LiteSVM, holder: &Holder, id: u64, programs: Vec<Pubkey>) -> CallGrant {
    let owner = &holder.fixture.owner;
    let address = holder.fixture.address;
    let grantee = funded_keypair(svm);
    let params = call_params(svm, holder, &grantee.pubkey(), programs);
    let grant = issue_grant(svm, owner, &address, id, params);
    let grant_vault = grant_vault_pda(&address, id);
    let grant_vault_b = create_ata(svm, owner, &holder.pool.mint_b, &grant_vault);
    CallGrant {
        id,
        grantee,
        grant,
        grant_vault,
        grant_vault_a: get_associated_token_address_with_program_id(
            &grant_vault,
            &holder.pool.mint_a,
            &holder.pool.token_program,
        ),
        grant_vault_b,
    }
}

/// Builds a `fund_grant` of `amount` of mint A for `grant`, signed and paid
/// by the owner device.
fn fund_ix(holder: &Holder, grant: &CallGrant, amount: u64) -> Instruction {
    let owner = holder.fixture.owner.pubkey();
    fund_grant_ix(
        &owner,
        &owner,
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &holder.pool.token_program,
        amount,
    )
}

/// Issues grant `id` of mint A allowing calls to `programs`, funds its grant
/// vault with [`FUNDS`] and creates its empty token account of mint B.
fn call_grant(svm: &mut LiteSVM, holder: &Holder, id: u64, programs: Vec<Pubkey>) -> CallGrant {
    let grant = unfunded_grant(svm, holder, id, programs);
    let fund = fund_ix(holder, &grant, FUNDS);
    send(svm, &[fund], &holder.fixture.owner, &[]).expect("fund_grant failed");
    grant
}

/// Creates a holder and its grant 0 of mint A allowing calls to `programs`.
fn caller(svm: &mut LiteSVM, programs: Vec<Pubkey>) -> (Holder, CallGrant) {
    let holder = holder(svm, &TOKEN_PROGRAM_ID);
    let grant = call_grant(svm, &holder, 0, programs);
    (holder, grant)
}

/// Creates a holder and its grant 0 of mint A allowing calls to the test
/// exchange, renewed so that its cap refills every [`PERIOD`] from now.
fn periodic_caller(svm: &mut LiteSVM) -> (Holder, CallGrant) {
    let (holder, grant) = caller(svm, vec![TEST_DEX_ID]);
    let params = RenewGrantParams {
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: PERIOD,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs: vec![TEST_DEX_ID],
    };
    let owner = holder.fixture.owner.pubkey();
    let ix = renew_grant_ix(&owner, &holder.fixture.address, &grant.grant, params);
    send_as_device(svm, &holder, ix).expect("renew_grant failed");
    (holder, grant)
}

/// Builds a swap of `amount_in` of mint A from the grant vault for mint B
/// paid to the grant vault.
fn grant_vault_swap_ix(holder: &Holder, grant: &CallGrant, amount_in: u64) -> Instruction {
    swap_ix(
        &holder.pool,
        &grant.grant_vault,
        &grant.grant_vault_a,
        &grant.grant_vault_b,
        amount_in,
        amount_in * RATE,
    )
}

/// Builds a `call_with_grant` signed by `signer` that swaps `amount_in`
/// through the grant vault.
fn swap_call_ix(
    holder: &Holder,
    grant: &CallGrant,
    signer: &Pubkey,
    amount_in: u64,
) -> Instruction {
    let swap = grant_vault_swap_ix(holder, grant, amount_in);
    call_with_grant_ix(signer, &holder.fixture.address, grant.id, swap)
}

/// Sends a swap of `amount_in` through the grant vault, signed by the grantee.
fn swap(
    svm: &mut LiteSVM,
    holder: &Holder,
    grant: &CallGrant,
    amount_in: u64,
) -> TransactionResult {
    let ix = swap_call_ix(holder, grant, &grant.grantee.pubkey(), amount_in);
    send(svm, &[ix], &grant.grantee, &[])
}

/// Sends `ix` signed and paid by the owner device of `holder`.
fn send_as_device(svm: &mut LiteSVM, holder: &Holder, ix: Instruction) -> TransactionResult {
    send(svm, &[ix], &holder.fixture.owner, &[])
}

/// Marks `key` as not signing `ix`, as a caller that cannot sign for it would.
fn unsigned(mut ix: Instruction, key: &Pubkey) -> Instruction {
    for meta in ix.accounts.iter_mut().filter(|meta| meta.pubkey == *key) {
        meta.is_signer = false;
    }
    ix
}

/// Returns the remaining cap of `grant`.
fn remaining(svm: &LiteSVM, grant: &Pubkey) -> u64 {
    fetch::<Grant>(svm, grant).remaining
}

/// Asserts that the grant vault holds [`FUNDS`] of mint A and no mint B,
/// that the vault holds the rest of [`DEPOSIT`], and that the grant has
/// `expected_remaining` left.
fn assert_unchanged(svm: &LiteSVM, holder: &Holder, grant: &CallGrant, expected_remaining: u64) {
    assert_eq!(token_balance(svm, &grant.grant_vault_a), FUNDS);
    assert_eq!(token_balance(svm, &grant.grant_vault_b), 0);
    assert_eq!(token_balance(svm, &holder.vault_a), DEPOSIT - FUNDS);
    assert_eq!(remaining(svm, &grant.grant), expected_remaining);
}

#[test]
fn funds_grant_vault_from_vault() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);

    assert_unchanged(&svm, &holder, &grant, CAP);
    assert_eq!(balance(&svm, &grant.grant_vault), 0);
}

#[test]
fn funds_grant_vault_again() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);

    send_as_device(&mut svm, &holder, fund_ix(&holder, &grant, FUNDS)).expect("fund_grant failed");

    assert_eq!(token_balance(&svm, &grant.grant_vault_a), 2 * FUNDS);
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT - 2 * FUNDS);
}

#[test]
fn rejects_funding_transfer_grant() {
    let mut svm = setup_with_test_dex();
    let holder = holder(&mut svm, &TOKEN_PROGRAM_ID);
    let grant = unfunded_grant(&mut svm, &holder, 0, vec![]);

    assert_custody_error(
        send_as_device(&mut svm, &holder, fund_ix(&holder, &grant, FUNDS)),
        CustodyError::NotCallGrant,
    );
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT);
    assert!(svm.get_account(&grant.grant_vault_a).is_none());
}

#[test]
fn funds_grant_vault_paid_by_separate_payer() {
    let mut svm = setup_with_test_dex();
    let holder = holder(&mut svm, &TOKEN_PROGRAM_ID);
    let device = &holder.fixture.second_device;
    let payer = funded_keypair(&mut svm);
    let params = call_params(&svm, &holder, &Pubkey::new_unique(), vec![TEST_DEX_ID]);
    issue_grant(&mut svm, device, &holder.fixture.address, 0, params);
    let device_lamports = balance(&svm, &device.pubkey());
    let ix = fund_grant_ix(
        &device.pubkey(),
        &payer.pubkey(),
        &holder.fixture.address,
        0,
        &holder.pool.mint_a,
        &TOKEN_PROGRAM_ID,
        FUNDS,
    );

    send(&mut svm, &[ix], &payer, &[device]).expect("fund_grant failed");

    let grant_vault = grant_vault_pda(&holder.fixture.address, 0);
    assert_eq!(
        token_balance(
            &svm,
            &get_associated_token_address(&grant_vault, &holder.pool.mint_a)
        ),
        FUNDS
    );
    assert_eq!(balance(&svm, &device.pubkey()), device_lamports);
    assert!(balance(&svm, &payer.pubkey()) < FUNDED_LAMPORTS);
}

#[test]
fn rejects_stranger_funding_grant() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let stranger = funded_keypair(&mut svm);
    let ix = fund_grant_ix(
        &stranger.pubkey(),
        &stranger.pubkey(),
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &TOKEN_PROGRAM_ID,
        FUNDS,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_funding_with_another_mint() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let owner = &holder.fixture.owner;
    let ix = fund_grant_ix(
        &owner.pubkey(),
        &owner.pubkey(),
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_b,
        &TOKEN_PROGRAM_ID,
        0,
    );

    assert_custody_error(
        send_as_device(&mut svm, &holder, ix),
        CustodyError::WrongAsset,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn swap_lowers_remaining_by_net_outflow() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);

    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");

    assert_eq!(
        token_balance(&svm, &grant.grant_vault_a),
        FUNDS - PER_CALL_CAP
    );
    assert_eq!(
        token_balance(&svm, &grant.grant_vault_b),
        PER_CALL_CAP * RATE
    );
    assert_eq!(token_balance(&svm, &holder.pool.pool_a), PER_CALL_CAP);
    assert_eq!(remaining(&svm, &grant.grant), CAP - PER_CALL_CAP);
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT - FUNDS);
    assert_eq!(token_balance(&svm, &holder.vault_b), 0);
}

#[test]
fn spends_whole_cap_over_several_swaps() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);

    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("first call failed");
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("second call failed");
    swap(&mut svm, &holder, &grant, CAP - 2 * PER_CALL_CAP).expect("last call failed");

    assert_eq!(token_balance(&svm, &grant.grant_vault_a), FUNDS - CAP);
    assert_eq!(token_balance(&svm, &grant.grant_vault_b), CAP * RATE);
    assert_eq!(remaining(&svm, &grant.grant), 0);
    assert_custody_error(
        swap(&mut svm, &holder, &grant, 1),
        CustodyError::CapExceeded,
    );
}

#[test]
fn refills_call_cap_after_period() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = periodic_caller(&mut svm);
    let renewed_at = now(&svm);
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("first call failed");
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("second call failed");
    swap(&mut svm, &holder, &grant, CAP - 2 * PER_CALL_CAP).expect("last call failed");
    warp_to(&mut svm, renewed_at + PERIOD);

    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");

    let state: Grant = fetch(&svm, &grant.grant);
    assert_eq!(state.remaining, CAP - PER_CALL_CAP);
    assert_eq!(state.last_reset, renewed_at + PERIOD);
    assert_eq!(
        token_balance(&svm, &grant.grant_vault_a),
        FUNDS - CAP - PER_CALL_CAP
    );
}

#[test]
fn rejects_call_outflow_before_period_ends() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = periodic_caller(&mut svm);
    let renewed_at = now(&svm);
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("first call failed");
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("second call failed");
    swap(&mut svm, &holder, &grant, CAP - 2 * PER_CALL_CAP).expect("last call failed");
    warp_to(&mut svm, renewed_at + PERIOD - 1);

    assert_custody_error(
        swap(&mut svm, &holder, &grant, 1),
        CustodyError::CapExceeded,
    );
    assert_eq!(token_balance(&svm, &grant.grant_vault_a), FUNDS - CAP);
    assert_eq!(remaining(&svm, &grant.grant), 0);
}

#[test]
fn allows_call_without_outflow() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);

    swap(&mut svm, &holder, &grant, 0).expect("call_with_grant failed");

    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn allows_any_listed_program() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![Pubkey::new_unique(), TEST_DEX_ID]);

    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");

    assert_eq!(remaining(&svm, &grant.grant), CAP - PER_CALL_CAP);
}

#[test]
fn rejects_stranger_calling() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let stranger = funded_keypair(&mut svm);
    let ix = swap_call_ix(&holder, &grant, &stranger.pubkey(), PER_CALL_CAP);

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotGrantee,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_device_calling_under_grant() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let ix = swap_call_ix(
        &holder,
        &grant,
        &holder.fixture.owner.pubkey(),
        PER_CALL_CAP,
    );

    assert_custody_error(
        send_as_device(&mut svm, &holder, ix),
        CustodyError::NotGrantee,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_program_not_in_list() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![Pubkey::new_unique()]);

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP),
        CustodyError::ProgramNotAllowed,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn transfer_grant_cannot_call() {
    let mut svm = setup_with_test_dex();
    let holder = holder(&mut svm, &TOKEN_PROGRAM_ID);
    let grant = unfunded_grant(&mut svm, &holder, 0, vec![]);

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP),
        CustodyError::ProgramNotAllowed,
    );
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT);
    assert_eq!(remaining(&svm, &grant.grant), CAP);
}

#[test]
fn rejects_listed_target_that_is_not_executable() {
    let mut svm = setup_with_test_dex();
    let target = Pubkey::new_unique();
    let (holder, grant) = caller(&mut svm, vec![target]);
    let mut ix = swap_call_ix(&holder, &grant, &grant.grantee.pubkey(), PER_CALL_CAP);
    let target_meta = ix
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == TEST_DEX_ID)
        .expect("target program not in instruction");
    target_meta.pubkey = target;

    assert_anchor_error(
        send(&mut svm, &[ix], &grant.grantee, &[]),
        ErrorCode::ConstraintExecutable,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_revoked_grant() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let ix = revoke_all_grants_ix(&holder.fixture.owner.pubkey(), &holder.fixture.address);
    send_as_device(&mut svm, &holder, ix).expect("revoke_all_grants failed");

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP),
        CustodyError::GrantDead,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn calls_at_expiry() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let expires_at = fetch::<Grant>(&svm, &grant.grant).expires_at;
    warp_to(&mut svm, expires_at);

    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");

    assert_eq!(remaining(&svm, &grant.grant), CAP - PER_CALL_CAP);
}

#[test]
fn rejects_expired_grant() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let expires_at = fetch::<Grant>(&svm, &grant.grant).expires_at;
    warp_to(&mut svm, expires_at + 1);

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP),
        CustodyError::GrantExpired,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_outflow_over_per_call_cap() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP + 1),
        CustodyError::PerCallCapExceeded,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_outflow_over_remaining() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("first call failed");
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("second call failed");

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP),
        CustodyError::CapExceeded,
    );
    assert_eq!(
        token_balance(&svm, &grant.grant_vault_a),
        FUNDS - 2 * PER_CALL_CAP
    );
    assert_eq!(remaining(&svm, &grant.grant), CAP - 2 * PER_CALL_CAP);
}

#[test]
fn sol_grant_cannot_allow_calls() {
    let mut svm = setup_with_test_dex();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: None,
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![],
        programs: vec![TEST_DEX_ID],
    };
    let ix = issue_grant_ix(
        &fixture.owner.pubkey(),
        &fixture.owner.pubkey(),
        &fixture.address,
        0,
        params,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        CustodyError::CallsNeedTokenGrant,
    );
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn call_cannot_reach_account_vault() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let swap = swap_ix(
        &holder.pool,
        &holder.fixture.vault,
        &holder.vault_a,
        &holder.vault_b,
        PER_CALL_CAP,
        PER_CALL_CAP * RATE,
    );
    let ix = call_with_grant_ix(
        &grant.grantee.pubkey(),
        &holder.fixture.address,
        grant.id,
        swap,
    );
    let ix = unsigned(ix, &holder.fixture.vault);

    assert_anchor_error(
        send(&mut svm, &[ix], &grant.grantee, &[]),
        ErrorCode::AccountNotSigner,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn call_grant_cannot_spend_tokens() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let destination = create_ata(
        &mut svm,
        &grant.grantee,
        &holder.pool.mint_a,
        &grant.grantee.pubkey(),
    );
    let ix = spend_token_ix(
        &grant.grantee.pubkey(),
        &holder.fixture.address,
        &grant.grant,
        &holder.pool.mint_a,
        &holder.vault_a,
        &destination,
        &TOKEN_PROGRAM_ID,
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &grant.grantee, &[]),
        CustodyError::CallGrantCannotTransfer,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
    assert_eq!(token_balance(&svm, &destination), 0);
}

#[test]
fn call_grant_cannot_spend_sol() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &holder.fixture.vault, DEPOSIT);
    let vault_lamports = balance(&svm, &holder.fixture.vault);
    let destination = Pubkey::new_unique();
    let ix = spend_sol_ix(
        &grant.grantee.pubkey(),
        &holder.fixture.address,
        &grant.grant,
        &destination,
        PER_CALL_CAP,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &grant.grantee, &[]),
        CustodyError::CallGrantCannotTransfer,
    );
    assert_eq!(balance(&svm, &holder.fixture.vault), vault_lamports);
    assert_eq!(remaining(&svm, &grant.grant), CAP);
}

#[test]
fn rejects_reentry_from_called_program() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let inner = sweep_grant_vault_ix(
        &grant.grant_vault,
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &grant.grant_vault_a,
        &TOKEN_PROGRAM_ID,
    );
    let reenter = reenter_ix(&grant.grant_vault, inner);
    let ix = call_with_grant_ix(
        &grant.grantee.pubkey(),
        &holder.fixture.address,
        grant.id,
        reenter,
    );

    assert_transaction_error(
        send(&mut svm, &[ix], &grant.grantee, &[]),
        TransactionError::InstructionError(0, InstructionError::ReentrancyNotAllowed),
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn sweep_returns_both_mints_and_rent_to_vault() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");
    let vault_lamports = balance(&svm, &holder.fixture.vault);
    let rent = balance(&svm, &grant.grant_vault_a) + balance(&svm, &grant.grant_vault_b);
    let owner = holder.fixture.owner.pubkey();
    let address = holder.fixture.address;

    for (mint, source) in [
        (holder.pool.mint_a, grant.grant_vault_a),
        (holder.pool.mint_b, grant.grant_vault_b),
    ] {
        let ix = sweep_grant_vault_ix(
            &owner,
            &address,
            grant.id,
            &mint,
            &source,
            &TOKEN_PROGRAM_ID,
        );
        send_as_device(&mut svm, &holder, ix).expect("sweep_grant_vault failed");
    }

    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT - PER_CALL_CAP);
    assert_eq!(token_balance(&svm, &holder.vault_b), PER_CALL_CAP * RATE);
    assert_eq!(balance(&svm, &grant.grant_vault_a), 0);
    assert_eq!(balance(&svm, &grant.grant_vault_b), 0);
    assert_eq!(balance(&svm, &holder.fixture.vault), vault_lamports + rent);
}

#[test]
fn sweeps_lamports_of_grant_vault() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &grant.grant_vault, DEPOSIT);
    let vault_lamports = balance(&svm, &holder.fixture.vault);
    let rent = balance(&svm, &grant.grant_vault_a);
    let ix = sweep_grant_vault_ix(
        &holder.fixture.owner.pubkey(),
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &grant.grant_vault_a,
        &TOKEN_PROGRAM_ID,
    );

    send_as_device(&mut svm, &holder, ix).expect("sweep_grant_vault failed");

    assert_eq!(balance(&svm, &grant.grant_vault), 0);
    assert_eq!(
        balance(&svm, &holder.fixture.vault),
        vault_lamports + rent + DEPOSIT
    );
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT);
}

#[test]
fn sweeps_grant_vault_after_grant_is_closed() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let owner = holder.fixture.owner.pubkey();
    let close = close_grant_ix(&owner, &holder.fixture.address, &grant.grant);
    send_as_device(&mut svm, &holder, close).expect("close_grant failed");
    let ix = sweep_grant_vault_ix(
        &owner,
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &grant.grant_vault_a,
        &TOKEN_PROGRAM_ID,
    );

    send_as_device(&mut svm, &holder, ix).expect("sweep_grant_vault failed");

    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT);
    assert_eq!(balance(&svm, &grant.grant_vault_a), 0);
}

#[test]
fn rejects_stranger_sweeping() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let stranger = funded_keypair(&mut svm);
    let ix = sweep_grant_vault_ix(
        &stranger.pubkey(),
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &grant.grant_vault_a,
        &TOKEN_PROGRAM_ID,
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn device_call_has_no_cap() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let swap = grant_vault_swap_ix(&holder, &grant, FUNDS);
    let ix = device_call_ix(
        &holder.fixture.owner.pubkey(),
        &holder.fixture.address,
        grant.id,
        swap,
    );

    send_as_device(&mut svm, &holder, ix).expect("device_call failed");

    assert_eq!(token_balance(&svm, &grant.grant_vault_a), 0);
    assert_eq!(token_balance(&svm, &grant.grant_vault_b), FUNDS * RATE);
    assert_eq!(remaining(&svm, &grant.grant), CAP);
}

#[test]
fn rejects_stranger_device_call() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let stranger = funded_keypair(&mut svm);
    let swap = grant_vault_swap_ix(&holder, &grant, PER_CALL_CAP);
    let ix = device_call_ix(&stranger.pubkey(), &holder.fixture.address, grant.id, swap);

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn rejects_device_call_to_this_program() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let revoke = revoke_all_grants_ix(&grant.grant_vault, &holder.fixture.address);
    let ix = device_call_ix(
        &holder.fixture.owner.pubkey(),
        &holder.fixture.address,
        grant.id,
        revoke,
    );

    assert_custody_error(
        send_as_device(&mut svm, &holder, ix),
        CustodyError::CallToSelf,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

/// Has the grantee of `grant` deposit [`PER_CALL_CAP`] of mint A from its
/// grant vault into a test exchange position owned by the grant vault, and
/// returns the position.
fn open_position(svm: &mut LiteSVM, holder: &Holder, grant: &CallGrant) -> Pubkey {
    let deposit = deposit_ix(
        &holder.pool,
        &grant.grant_vault,
        &grant.grantee.pubkey(),
        &grant.grant_vault_a,
        PER_CALL_CAP,
    );
    let ix = call_with_grant_ix(
        &grant.grantee.pubkey(),
        &holder.fixture.address,
        grant.id,
        deposit,
    );
    send(svm, &[ix], &grant.grantee, &[]).expect("deposit failed");
    position_pda(&grant.grant_vault, &holder.pool.mint_a)
}

#[test]
fn device_call_unwinds_position_of_grant() {
    let mut svm = setup_with_test_dex();
    let (holder, grant) = caller(&mut svm, vec![TEST_DEX_ID]);
    let position = open_position(&mut svm, &holder, &grant);
    assert_eq!(remaining(&svm, &grant.grant), CAP - PER_CALL_CAP);
    let withdraw = withdraw_ix(
        &holder.pool,
        &grant.grant_vault,
        &position,
        &grant.grant_vault_a,
        PER_CALL_CAP,
    );
    let owner = holder.fixture.owner.pubkey();
    let unwind = device_call_ix(&owner, &holder.fixture.address, grant.id, withdraw);
    let sweep = sweep_grant_vault_ix(
        &owner,
        &holder.fixture.address,
        grant.id,
        &holder.pool.mint_a,
        &grant.grant_vault_a,
        &TOKEN_PROGRAM_ID,
    );

    send(&mut svm, &[unwind, sweep], &holder.fixture.owner, &[]).expect("unwind failed");

    assert_eq!(fetch::<Position>(&svm, &position).amount, 0);
    assert_eq!(token_balance(&svm, &holder.pool.pool_a), 0);
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT);
}

/// Has the grantee of `attacker` call a test exchange `withdraw` of
/// `position` to `loot`, naming `owner` as the position owner.
fn steal_position(
    svm: &mut LiteSVM,
    holder: &Holder,
    attacker: &CallGrant,
    owner: &Pubkey,
    position: &Pubkey,
    loot: &Pubkey,
) -> TransactionResult {
    let withdraw = withdraw_ix(&holder.pool, owner, position, loot, PER_CALL_CAP);
    let ix = call_with_grant_ix(
        &attacker.grantee.pubkey(),
        &holder.fixture.address,
        attacker.id,
        withdraw,
    );
    send(svm, &[unsigned(ix, owner)], &attacker.grantee, &[])
}

#[test]
fn attack_cross_grant_position_withdrawal() {
    let mut svm = setup_with_test_dex();
    let (holder, victim) = caller(&mut svm, vec![TEST_DEX_ID]);
    let attacker = call_grant(&mut svm, &holder, 1, vec![TEST_DEX_ID]);
    let position = open_position(&mut svm, &holder, &victim);
    let loot = create_ata(
        &mut svm,
        &attacker.grantee,
        &holder.pool.mint_a,
        &attacker.grantee.pubkey(),
    );

    assert_anchor_error(
        steal_position(
            &mut svm,
            &holder,
            &attacker,
            &attacker.grant_vault,
            &position,
            &loot,
        ),
        ErrorCode::ConstraintSeeds,
    );
    assert_anchor_error(
        steal_position(
            &mut svm,
            &holder,
            &attacker,
            &victim.grant_vault,
            &position,
            &loot,
        ),
        ErrorCode::AccountNotSigner,
    );
    assert_eq!(fetch::<Position>(&svm, &position).amount, PER_CALL_CAP);
    assert_eq!(token_balance(&svm, &holder.pool.pool_a), PER_CALL_CAP);
    assert_eq!(token_balance(&svm, &loot), 0);
    assert_eq!(remaining(&svm, &attacker.grant), CAP);
}

#[test]
fn swap_token_2022_lowers_remaining_by_net_outflow() {
    let mut svm = setup_with_test_dex();
    let holder = holder(&mut svm, &TOKEN_2022_PROGRAM_ID);
    let grant = call_grant(&mut svm, &holder, 0, vec![TEST_DEX_ID]);

    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");

    assert_eq!(
        token_balance(&svm, &grant.grant_vault_a),
        FUNDS - PER_CALL_CAP
    );
    assert_eq!(
        token_balance(&svm, &grant.grant_vault_b),
        PER_CALL_CAP * RATE
    );
    assert_eq!(remaining(&svm, &grant.grant), CAP - PER_CALL_CAP);
    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT - FUNDS);
}

#[test]
fn rejects_token_2022_outflow_over_per_call_cap() {
    let mut svm = setup_with_test_dex();
    let holder = holder(&mut svm, &TOKEN_2022_PROGRAM_ID);
    let grant = call_grant(&mut svm, &holder, 0, vec![TEST_DEX_ID]);

    assert_custody_error(
        swap(&mut svm, &holder, &grant, PER_CALL_CAP + 1),
        CustodyError::PerCallCapExceeded,
    );
    assert_unchanged(&svm, &holder, &grant, CAP);
}

#[test]
fn sweep_returns_token_2022_to_vault() {
    let mut svm = setup_with_test_dex();
    let holder = holder(&mut svm, &TOKEN_2022_PROGRAM_ID);
    let grant = call_grant(&mut svm, &holder, 0, vec![TEST_DEX_ID]);
    swap(&mut svm, &holder, &grant, PER_CALL_CAP).expect("call_with_grant failed");
    let owner = holder.fixture.owner.pubkey();
    let address = holder.fixture.address;

    for (mint, source) in [
        (holder.pool.mint_a, grant.grant_vault_a),
        (holder.pool.mint_b, grant.grant_vault_b),
    ] {
        let ix = sweep_grant_vault_ix(
            &owner,
            &address,
            grant.id,
            &mint,
            &source,
            &TOKEN_2022_PROGRAM_ID,
        );
        send_as_device(&mut svm, &holder, ix).expect("sweep_grant_vault failed");
    }

    assert_eq!(token_balance(&svm, &holder.vault_a), DEPOSIT - PER_CALL_CAP);
    assert_eq!(token_balance(&svm, &holder.vault_b), PER_CALL_CAP * RATE);
    assert_eq!(balance(&svm, &grant.grant_vault_a), 0);
    assert_eq!(balance(&svm, &grant.grant_vault_b), 0);
}

/// An account holding tokens of a Token-2022 mint with an extension, and
/// its call grant 0 of that mint, not yet funded.
struct ExtensionGrant {
    /// The account and its devices.
    fixture: Fixture,
    /// Mint of the grant.
    mint: Pubkey,
    /// Vault token account holding [`DEPOSIT`].
    vault_ata: Pubkey,
    /// Grant vault token account of the mint, created by the first funding.
    grant_vault_ata: Pubkey,
}

/// Creates an account whose vault `deposit` fills with [`DEPOSIT`] tokens
/// of a new Token-2022 mint, and issues its call grant 0 of that mint.
fn extension_grant(
    svm: &mut LiteSVM,
    deposit: impl FnOnce(&mut LiteSVM, &Pubkey) -> (Pubkey, Pubkey),
) -> ExtensionGrant {
    let fixture = account_with_two_devices(svm);
    let (mint, vault_ata) = deposit(svm, &fixture.vault);
    let grantee = Pubkey::new_unique();
    let params = IssueGrantParams {
        grantee,
        mint: Some(mint),
        per_call_cap: PER_CALL_CAP,
        cap: CAP,
        period: 0,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs: vec![TEST_DEX_ID],
    };
    issue_grant(svm, &fixture.owner, &fixture.address, 0, params);
    let grant_vault_ata = get_associated_token_address_with_program_id(
        &grant_vault_pda(&fixture.address, 0),
        &mint,
        &TOKEN_2022_PROGRAM_ID,
    );
    ExtensionGrant {
        fixture,
        mint,
        vault_ata,
        grant_vault_ata,
    }
}

/// Builds a `fund_grant` of `amount` for `grant`, signed and paid by the owner device.
fn extension_fund_ix(grant: &ExtensionGrant, amount: u64) -> Instruction {
    let owner = grant.fixture.owner.pubkey();
    fund_grant_ix(
        &owner,
        &owner,
        &grant.fixture.address,
        0,
        &grant.mint,
        &TOKEN_2022_PROGRAM_ID,
        amount,
    )
}

/// Builds a `sweep_grant_vault` of the grant vault token account of
/// `grant`, signed by the owner device.
fn extension_sweep_ix(grant: &ExtensionGrant) -> Instruction {
    sweep_grant_vault_ix(
        &grant.fixture.owner.pubkey(),
        &grant.fixture.address,
        0,
        &grant.mint,
        &grant.grant_vault_ata,
        &TOKEN_2022_PROGRAM_ID,
    )
}

#[test]
fn funds_and_sweeps_through_accepting_transfer_hook() {
    let mut svm = setup_with_test_hook();
    let grant = extension_grant(&mut svm, |svm, vault| {
        deposit_hooked_tokens(svm, vault, HookMode::Count, DEPOSIT)
    });
    let owner = &grant.fixture.owner;
    let fund = with_hook_accounts(extension_fund_ix(&grant, FUNDS), &grant.mint);
    send(&mut svm, &[fund], owner, &[]).expect("fund_grant failed");
    assert_eq!(token_balance(&svm, &grant.grant_vault_ata), FUNDS);

    let sweep = with_hook_accounts(extension_sweep_ix(&grant), &grant.mint);
    send(&mut svm, &[sweep], owner, &[]).expect("sweep_grant_vault failed");

    assert_eq!(token_balance(&svm, &grant.vault_ata), DEPOSIT);
    assert_eq!(balance(&svm, &grant.grant_vault_ata), 0);
    let counter = hook_counter(&svm, &grant.mint);
    assert_eq!(counter.transfers, 2);
    assert_eq!(counter.amount, 2 * FUNDS);
}

#[test]
fn rejecting_transfer_hook_blocks_funding() {
    let mut svm = setup_with_test_hook();
    let grant = extension_grant(&mut svm, |svm, vault| {
        deposit_hooked_tokens(svm, vault, HookMode::Reject, DEPOSIT)
    });
    let fund = with_hook_accounts(extension_fund_ix(&grant, FUNDS), &grant.mint);

    assert_hook_error(
        send(&mut svm, &[fund], &grant.fixture.owner, &[]),
        HookError::Rejected,
    );
    assert_eq!(token_balance(&svm, &grant.vault_ata), DEPOSIT);
    assert_eq!(balance(&svm, &grant.grant_vault_ata), 0);
}

#[test]
fn sweeps_transfer_fee_grant_vault_after_fees_are_harvested() {
    let mut svm = setup();
    let fee = MintExtension::TransferFee {
        basis_points: FEE_BASIS_POINTS,
        maximum_fee: u64::MAX,
    };
    let grant = extension_grant(&mut svm, |svm, vault| {
        deposit_extension_tokens(svm, vault, fee, DEPOSIT)
    });
    let owner = &grant.fixture.owner;
    send(&mut svm, &[extension_fund_ix(&grant, FUNDS)], owner, &[]).expect("fund_grant failed");
    let funded = FUNDS - FUNDS / 100;
    assert_eq!(token_balance(&svm, &grant.grant_vault_ata), funded);

    assert_token_2022_error(
        send(&mut svm, &[extension_sweep_ix(&grant)], owner, &[]),
        TokenError::AccountHasWithheldTransferFees,
    );
    let harvest = harvest_ix(&grant.mint, &[&grant.grant_vault_ata]);
    send(&mut svm, &[harvest], owner, &[]).expect("harvest failed");
    send(&mut svm, &[extension_sweep_ix(&grant)], owner, &[]).expect("sweep_grant_vault failed");

    assert_eq!(
        token_balance(&svm, &grant.vault_ata),
        DEPOSIT - FUNDS + funded - funded.div_ceil(100)
    );
    assert_eq!(balance(&svm, &grant.grant_vault_ata), 0);
}
