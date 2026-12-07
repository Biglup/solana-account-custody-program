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

//! Tests for issuing, renewing, closing and revoking grants.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{
    CustodyAccount, CustodyError, Grant, IssueGrantParams, RenewGrantParams, MAX_PROGRAMS,
    MAX_RECIPIENTS, MIN_PERIOD,
};
use anchor_lang::{
    error::ErrorCode,
    prelude::{pubkey, Pubkey},
    solana_program::bpf_loader_upgradeable,
    system_program,
};
use anchor_spl::{associated_token, token, token_2022};
use common::*;
use litesvm::{types::TransactionResult, LiteSVM};
use solana_keypair::Keypair;
use solana_signer::Signer;

/// Seconds between issuance and the expiry of the test grants.
const LIFETIME: i64 = 3_600;

/// Returns the terms of a SOL grant to a new grantee that expires after [`LIFETIME`].
fn sol_params(svm: &LiteSVM) -> IssueGrantParams {
    IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: None,
        per_call_cap: 100,
        cap: 1_000,
        period: 0,
        expires_at: now(svm) + LIFETIME,
        recipients: vec![],
        programs: vec![],
    }
}

/// Returns the terms of a grant of a new mint to a new grantee that expires after [`LIFETIME`].
fn token_params(svm: &LiteSVM) -> IssueGrantParams {
    IssueGrantParams {
        mint: Some(Pubkey::new_unique()),
        ..sol_params(svm)
    }
}

/// Returns the terms of a call grant of a new mint listing one new program.
fn call_params(svm: &LiteSVM) -> IssueGrantParams {
    IssueGrantParams {
        programs: vec![Pubkey::new_unique()],
        ..token_params(svm)
    }
}

/// Returns renewal terms of a transfer grant with higher caps, a cap that
/// refills every [`MIN_PERIOD`], one listed recipient and an expiry twice
/// [`LIFETIME`] from now.
fn renew_params(svm: &LiteSVM) -> RenewGrantParams {
    RenewGrantParams {
        per_call_cap: 200,
        cap: 2_000,
        period: MIN_PERIOD,
        expires_at: now(svm) + 2 * LIFETIME,
        recipients: vec![Pubkey::new_unique()],
        programs: vec![],
    }
}

/// Sends a `renew_grant` of `grant` with `params` signed by `device`.
fn renew(
    svm: &mut LiteSVM,
    device: &Keypair,
    account: &Pubkey,
    grant: &Pubkey,
    params: RenewGrantParams,
) -> TransactionResult {
    let ix = renew_grant_ix(&device.pubkey(), account, grant, params);
    send(svm, &[ix], device, &[])
}

#[test]
fn issues_grant_with_every_field() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let ix = revoke_all_grants_ix(&fixture.owner.pubkey(), &fixture.address);
    send(&mut svm, &[ix], &fixture.owner, &[]).expect("revoke_all_grants failed");
    let payer = funded_keypair(&mut svm);
    let params = IssueGrantParams {
        grantee: Pubkey::new_unique(),
        mint: Some(Pubkey::new_unique()),
        per_call_cap: 100,
        cap: 250,
        period: 86_400,
        expires_at: now(&svm) + LIFETIME,
        recipients: vec![Pubkey::new_unique(), Pubkey::new_unique()],
        programs: vec![],
    };
    let ix = issue_grant_ix(
        &fixture.second_device.pubkey(),
        &payer.pubkey(),
        &fixture.address,
        0,
        params.clone(),
    );
    let device_balance = balance(&svm, &fixture.second_device.pubkey());

    send(&mut svm, &[ix], &payer, &[&fixture.second_device]).expect("issue_grant failed");

    let (address, bump) = grant_pda(&fixture.address, 0);
    let grant: Grant = fetch(&svm, &address);
    assert_eq!(grant.account, fixture.address);
    assert_eq!(grant.id, 0);
    assert_eq!(grant.grantee, params.grantee);
    assert_eq!(grant.generation, 1);
    assert_eq!(grant.mint, params.mint);
    assert_eq!(grant.per_call_cap, params.per_call_cap);
    assert_eq!(grant.cap, params.cap);
    assert_eq!(grant.remaining, params.cap);
    assert_eq!(grant.period, params.period);
    assert_eq!(grant.last_reset, now(&svm));
    assert_eq!(grant.expires_at, params.expires_at);
    assert_eq!(grant.recipients, params.recipients);
    assert_eq!(grant.programs, params.programs);
    assert_eq!(grant.bump, bump);
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(account.next_grant_id, 1);
    assert_eq!(
        account.devices,
        ed25519_devices(&[fixture.owner.pubkey(), fixture.second_device.pubkey()])
    );
    assert_eq!(
        balance(&svm, &fixture.second_device.pubkey()),
        device_balance
    );
}

#[test]
fn issues_grants_at_increasing_ids() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let first_params = sol_params(&svm);
    let second_params = sol_params(&svm);

    let first = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        0,
        first_params.clone(),
    );
    let second = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        1,
        second_params.clone(),
    );

    let first: Grant = fetch(&svm, &first);
    let second: Grant = fetch(&svm, &second);
    assert_eq!((first.id, first.grantee), (0, first_params.grantee));
    assert_eq!((second.id, second.grantee), (1, second_params.grantee));
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(account.next_grant_id, 2);
}

#[test]
fn accepts_max_recipients() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        recipients: (0..MAX_RECIPIENTS).map(|_| Pubkey::new_unique()).collect(),
        ..sol_params(&svm)
    };

    let address = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        0,
        params.clone(),
    );

    let grant: Grant = fetch(&svm, &address);
    assert_eq!(grant.recipients, params.recipients);
}

#[test]
fn rejects_grant_address_not_at_next_grant_id() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let ix = issue_grant_ix(
        &fixture.owner.pubkey(),
        &fixture.owner.pubkey(),
        &fixture.address,
        1,
        sol_params(&svm),
    );

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::ConstraintSeeds,
    );
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(account.next_grant_id, 0);
}

#[test]
fn rejects_stranger_issuing_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let stranger = funded_keypair(&mut svm);
    let ix = issue_grant_ix(
        &stranger.pubkey(),
        &stranger.pubkey(),
        &fixture.address,
        0,
        sol_params(&svm),
    );

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
}

#[test]
fn rejects_zero_per_call_cap() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        per_call_cap: 0,
        ..sol_params(&svm)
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
        CustodyError::InvalidCap,
    );
}

#[test]
fn rejects_zero_cap() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        cap: 0,
        ..sol_params(&svm)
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
        CustodyError::InvalidCap,
    );
}

#[test]
fn rejects_per_call_cap_over_cap() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        per_call_cap: 1_001,
        ..sol_params(&svm)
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
        CustodyError::InvalidCap,
    );
}

#[test]
fn issues_grant_with_per_call_cap_equal_to_cap() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        per_call_cap: 1_000,
        ..sol_params(&svm)
    };

    let address = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);

    let grant: Grant = fetch(&svm, &address);
    assert_eq!(grant.per_call_cap, grant.remaining);
}

#[test]
fn rejects_period_shorter_than_minimum() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);

    for period in [-1, 1, MIN_PERIOD - 1] {
        let params = IssueGrantParams {
            period,
            ..sol_params(&svm)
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
            CustodyError::InvalidPeriod,
        );
    }
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn issues_grant_with_minimum_period() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        period: MIN_PERIOD,
        ..sol_params(&svm)
    };

    let address = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);

    let grant: Grant = fetch(&svm, &address);
    assert_eq!(grant.period, MIN_PERIOD);
}

#[test]
fn rejects_expiry_not_in_future() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        expires_at: now(&svm),
        ..sol_params(&svm)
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
        CustodyError::InvalidExpiry,
    );
}

#[test]
fn rejects_too_many_recipients() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        recipients: (0..=MAX_RECIPIENTS).map(|_| Pubkey::new_unique()).collect(),
        ..sol_params(&svm)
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
        CustodyError::TooManyRecipients,
    );
}

#[test]
fn rejects_duplicate_recipients() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let recipient = Pubkey::new_unique();
    let params = IssueGrantParams {
        recipients: vec![recipient, Pubkey::new_unique(), recipient],
        ..sol_params(&svm)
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
        CustodyError::DuplicateRecipient,
    );
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn accepts_max_programs() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        programs: (0..MAX_PROGRAMS).map(|_| Pubkey::new_unique()).collect(),
        ..token_params(&svm)
    };

    let address = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        0,
        params.clone(),
    );

    let grant: Grant = fetch(&svm, &address);
    assert_eq!(grant.programs, params.programs);
}

#[test]
fn rejects_recipients_on_call_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        recipients: vec![Pubkey::new_unique()],
        programs: vec![Pubkey::new_unique()],
        ..token_params(&svm)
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
        CustodyError::RecipientsNeedTransferGrant,
    );
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn rejects_too_many_programs() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        programs: (0..=MAX_PROGRAMS).map(|_| Pubkey::new_unique()).collect(),
        ..token_params(&svm)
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
        CustodyError::TooManyPrograms,
    );
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn rejects_duplicate_programs() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let program = Pubkey::new_unique();
    let params = IssueGrantParams {
        programs: vec![program, Pubkey::new_unique(), program],
        ..token_params(&svm)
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
        CustodyError::DuplicateProgram,
    );
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn rejects_programs_on_sol_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = IssueGrantParams {
        programs: vec![Pubkey::new_unique()],
        ..sol_params(&svm)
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
fn rejects_every_forbidden_program() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let forbidden = [
        system_program::ID,
        token::ID,
        token_2022::ID,
        associated_token::ID,
        bpf_loader_upgradeable::ID,
        pubkey!("BPFLoader2111111111111111111111111111111111"),
        pubkey!("BPFLoader1111111111111111111111111111111111"),
        pubkey!("LoaderV411111111111111111111111111111111111"),
        account_custody::ID,
        pubkey!("Stake11111111111111111111111111111111111111"),
        pubkey!("Vote111111111111111111111111111111111111111"),
        pubkey!("Config1111111111111111111111111111111111111"),
        pubkey!("StakeConfig11111111111111111111111111111111"),
    ];

    for program in forbidden {
        let params = IssueGrantParams {
            programs: vec![Pubkey::new_unique(), program],
            ..token_params(&svm)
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
            CustodyError::ForbiddenProgram,
        );
    }
    assert!(svm.get_account(&grant_pda(&fixture.address, 0).0).is_none());
}

#[test]
fn renew_extends_expiry_and_resets_remaining() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let grantee = funded_keypair(&mut svm);
    let issued = IssueGrantParams {
        grantee: grantee.pubkey(),
        ..sol_params(&svm)
    };
    let grant = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        0,
        issued.clone(),
    );
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, FUNDED_LAMPORTS / 2);
    let ix = spend_sol_ix(
        &grantee.pubkey(),
        &fixture.address,
        &grant,
        &depositor.pubkey(),
        issued.per_call_cap,
    );
    send(&mut svm, &[ix], &grantee, &[]).expect("spend_sol failed");
    let renewed_at = now(&svm) + 1;
    warp_to(&mut svm, renewed_at);
    let params = renew_params(&svm);

    renew(
        &mut svm,
        &fixture.second_device,
        &fixture.address,
        &grant,
        params.clone(),
    )
    .expect("renew_grant failed");

    let (_, bump) = grant_pda(&fixture.address, 0);
    let grant: Grant = fetch(&svm, &grant);
    assert_eq!(grant.account, fixture.address);
    assert_eq!(grant.id, 0);
    assert_eq!(grant.grantee, grantee.pubkey());
    assert_eq!(grant.generation, 0);
    assert_eq!(grant.mint, None);
    assert_eq!(grant.per_call_cap, params.per_call_cap);
    assert_eq!(grant.cap, params.cap);
    assert_eq!(grant.remaining, params.cap);
    assert_eq!(grant.period, params.period);
    assert_eq!(grant.last_reset, renewed_at);
    assert_eq!(grant.expires_at, params.expires_at);
    assert_eq!(grant.recipients, params.recipients);
    assert_eq!(grant.programs, params.programs);
    assert_eq!(grant.bump, bump);
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(account.next_grant_id, 1);
}

#[test]
fn renews_expired_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let grantee = funded_keypair(&mut svm);
    let issued = IssueGrantParams {
        grantee: grantee.pubkey(),
        ..sol_params(&svm)
    };
    let grant = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        0,
        issued.clone(),
    );
    let depositor = funded_keypair(&mut svm);
    transfer_sol(&mut svm, &depositor, &fixture.vault, FUNDED_LAMPORTS / 2);
    warp_to(&mut svm, issued.expires_at + 1);
    let params = RenewGrantParams {
        recipients: vec![grantee.pubkey()],
        ..renew_params(&svm)
    };

    renew(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        &grant,
        params.clone(),
    )
    .expect("renew_grant failed");

    let state: Grant = fetch(&svm, &grant);
    assert_eq!(state.remaining, params.cap);
    assert_eq!(state.expires_at, params.expires_at);
    assert!(state.expires_at > now(&svm));
    let ix = spend_sol_ix(
        &grantee.pubkey(),
        &fixture.address,
        &grant,
        &grantee.pubkey(),
        params.per_call_cap,
    );
    send(&mut svm, &[ix], &grantee, &[]).expect("spend_sol failed");
    let state: Grant = fetch(&svm, &grant);
    assert_eq!(state.remaining, params.cap - params.per_call_cap);
}

#[test]
fn renews_call_grant_with_other_programs() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = call_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let params = RenewGrantParams {
        recipients: vec![],
        programs: (0..MAX_PROGRAMS).map(|_| Pubkey::new_unique()).collect(),
        ..renew_params(&svm)
    };

    renew(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        &grant,
        params.clone(),
    )
    .expect("renew_grant failed");

    let grant: Grant = fetch(&svm, &grant);
    assert_eq!(grant.programs, params.programs);
}

#[test]
fn rejects_stranger_renewing_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let before = svm.get_account(&grant);
    let stranger = funded_keypair(&mut svm);
    let params = renew_params(&svm);

    assert_custody_error(
        renew(&mut svm, &stranger, &fixture.address, &grant, params),
        CustodyError::NotDevice,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewing_revoked_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let ix = revoke_all_grants_ix(&fixture.owner.pubkey(), &fixture.address);
    send(&mut svm, &[ix], &fixture.owner, &[]).expect("revoke_all_grants failed");
    let before = svm.get_account(&grant);
    let params = renew_params(&svm);

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::GrantDead,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewing_grant_of_another_account() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let other = account_with_two_devices(&mut svm);
    let issued = sol_params(&svm);
    let grant = issue_grant(&mut svm, &other.owner, &other.address, 0, issued);
    let before = svm.get_account(&grant);
    let params = renew_params(&svm);

    assert_anchor_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        ErrorCode::ConstraintHasOne,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewal_with_expiry_not_in_future() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = sol_params(&svm);
    let grant = issue_grant(
        &mut svm,
        &fixture.owner,
        &fixture.address,
        0,
        issued.clone(),
    );
    warp_to(&mut svm, issued.expires_at + 1);
    let before = svm.get_account(&grant);
    let params = RenewGrantParams {
        expires_at: now(&svm),
        ..renew_params(&svm)
    };

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::InvalidExpiry,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewal_with_period_shorter_than_minimum() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let before = svm.get_account(&grant);
    let params = RenewGrantParams {
        period: MIN_PERIOD - 1,
        ..renew_params(&svm)
    };

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::InvalidPeriod,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewal_listing_forbidden_program() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = call_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let before = svm.get_account(&grant);
    let params = RenewGrantParams {
        recipients: vec![],
        programs: vec![Pubkey::new_unique(), token::ID],
        ..renew_params(&svm)
    };

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::ForbiddenProgram,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewal_turning_transfer_grant_into_call_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = token_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let before = svm.get_account(&grant);
    let params = RenewGrantParams {
        programs: vec![Pubkey::new_unique()],
        ..renew_params(&svm)
    };

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::GrantKindChanged,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewal_turning_call_grant_into_transfer_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = call_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let before = svm.get_account(&grant);
    let params = renew_params(&svm);

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::GrantKindChanged,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn rejects_renewal_listing_recipients_on_call_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issued = call_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, issued);
    let before = svm.get_account(&grant);
    let params = RenewGrantParams {
        programs: vec![Pubkey::new_unique()],
        ..renew_params(&svm)
    };

    assert_custody_error(
        renew(&mut svm, &fixture.owner, &fixture.address, &grant, params),
        CustodyError::RecipientsNeedTransferGrant,
    );
    assert_eq!(svm.get_account(&grant), before);
}

#[test]
fn closes_live_grant_and_refunds_vault() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
    let rent = balance(&svm, &grant);
    let ix = close_grant_ix(&fixture.second_device.pubkey(), &fixture.address, &grant);

    send(&mut svm, &[ix], &fixture.second_device, &[]).expect("close_grant failed");

    assert_eq!(balance(&svm, &grant), 0);
    assert_eq!(balance(&svm, &fixture.vault), rent);
}

#[test]
fn closes_revoked_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
    let rent = balance(&svm, &grant);
    let ix = revoke_all_grants_ix(&fixture.owner.pubkey(), &fixture.address);
    send(&mut svm, &[ix], &fixture.owner, &[]).expect("revoke_all_grants failed");
    let ix = close_grant_ix(&fixture.owner.pubkey(), &fixture.address, &grant);

    send(&mut svm, &[ix], &fixture.owner, &[]).expect("close_grant failed");

    assert_eq!(balance(&svm, &grant), 0);
    assert_eq!(balance(&svm, &fixture.vault), rent);
}

#[test]
fn closes_expired_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = sol_params(&svm);
    let expires_at = params.expires_at;
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
    let rent = balance(&svm, &grant);
    warp_to(&mut svm, expires_at + 1);
    let ix = close_grant_ix(&fixture.owner.pubkey(), &fixture.address, &grant);

    send(&mut svm, &[ix], &fixture.owner, &[]).expect("close_grant failed");

    assert_eq!(balance(&svm, &grant), 0);
    assert_eq!(balance(&svm, &fixture.vault), rent);
}

#[test]
fn rejects_stranger_closing_grant() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
    let stranger = funded_keypair(&mut svm);
    let ix = close_grant_ix(&stranger.pubkey(), &fixture.address, &grant);

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    assert!(svm.get_account(&grant).is_some());
}

#[test]
fn rejects_grant_of_another_account() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let other = account_with_two_devices(&mut svm);
    let params = sol_params(&svm);
    let grant = issue_grant(&mut svm, &other.owner, &other.address, 0, params);
    let ix = close_grant_ix(&fixture.owner.pubkey(), &fixture.address, &grant);

    assert_anchor_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        ErrorCode::ConstraintHasOne,
    );
    assert!(svm.get_account(&grant).is_some());
}

#[test]
fn revoke_all_grants_raises_generation() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let params = sol_params(&svm);
    let grant = issue_grant(&mut svm, &fixture.owner, &fixture.address, 0, params);
    let ix = revoke_all_grants_ix(&fixture.second_device.pubkey(), &fixture.address);

    send(&mut svm, &[ix], &fixture.second_device, &[]).expect("revoke_all_grants failed");

    let account: CustodyAccount = fetch(&svm, &fixture.address);
    let grant: Grant = fetch(&svm, &grant);
    assert_eq!(account.generation, 1);
    assert_ne!(grant.generation, account.generation);
}

#[test]
fn rejects_stranger_revoking_grants() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let stranger = funded_keypair(&mut svm);
    let ix = revoke_all_grants_ix(&stranger.pubkey(), &fixture.address);

    assert_custody_error(
        send(&mut svm, &[ix], &stranger, &[]),
        CustodyError::NotDevice,
    );
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(account.generation, 0);
}
