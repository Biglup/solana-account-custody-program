//! Attack suite.
//!
//! Each test mounts one standard Solana attack as a real transaction and
//! asserts that the program refuses it and that no funds move.

#![allow(clippy::result_large_err)]

mod common;

use account_custody::{CustodyAccount, CustodyError, Grant, IssueGrantParams, MAX_DEVICES};
use anchor_lang::{error::ErrorCode, prelude::Pubkey, solana_program::instruction::Instruction};
use common::*;
use litesvm::LiteSVM;
use litesvm_token::spl_token::error::TokenError;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_interface::error::SystemError;

/// Lamports or tokens deposited to the vault of each attacked account.
const DEPOSIT: u64 = 1_000_000_000;

/// Per call cap of the test grants.
const PER_CALL_CAP: u64 = 100_000_000;

/// Total cap of the test grants.
const CAP: u64 = 250_000_000;

/// Seconds between issuance and the expiry of the test grants.
const LIFETIME: i64 = 3_600;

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
        devices: vec![attacker.pubkey()],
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
        devices: vec![attacker.pubkey()],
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
    let ix = create_account_ix(&victim, &attacker.pubkey(), vec![victim, attacker.pubkey()]);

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
        vec![attacker.pubkey()],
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
    assert!(!account.is_device(&attacker.pubkey()));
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

/// Only the vault's associated token account can be spent from, not another vault owned token account.
#[test]
fn attack_token_substitution_source_not_vault_ata() {
    let mut svm = setup();
    let fixture = account_with_two_devices(&mut svm);
    let issuer = funded_keypair(&mut svm);
    let mint = create_mint(&mut svm, &issuer, &issuer.pubkey(), 6);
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
        vec![fixture.owner.pubkey(); MAX_DEVICES],
    );

    assert_custody_error(
        send(&mut svm, &[ix], &fixture.owner, &[]),
        CustodyError::DuplicateDevice,
    );
    let account: CustodyAccount = fetch(&svm, &fixture.address);
    assert_eq!(
        account.devices,
        vec![fixture.owner.pubkey(), fixture.second_device.pubkey()]
    );
}
