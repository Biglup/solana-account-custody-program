//! Shared helpers for the account custody integration tests.
//!
//! Tests run the built program in LiteSVM and send real transactions.

#![allow(dead_code, clippy::result_large_err)]

use account_custody::{
    accounts, instruction, CustodyError, IssueGrantParams, ACCOUNT_SEED, GRANT_SEED,
    ID as PROGRAM_ID, VAULT_SEED,
};
use anchor_lang::{
    error::{ErrorCode, ERROR_CODE_OFFSET},
    prelude::Pubkey,
    solana_program::{
        instruction::{error::InstructionError, Instruction},
        program_pack::Pack,
    },
    system_program, AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas,
};
use anchor_spl::token_2022::{
    spl_token_2022::instruction as token_2022_instruction, ID as TOKEN_2022_PROGRAM_ID,
};
use litesvm::{types::TransactionResult, LiteSVM};
use litesvm_token::{
    get_spl_account,
    spl_token::{
        error::TokenError,
        state::{Account as TokenAccount, Mint},
        ID as TOKEN_PROGRAM_ID,
    },
};
use solana_clock::Clock;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_system_interface::error::SystemError;
use solana_transaction::Transaction;
use solana_transaction_error::TransactionError;

/// Lamports given to every funded test keypair.
pub const FUNDED_LAMPORTS: u64 = 10_000_000_000;

/// Path of the program binary produced by `anchor build`.
const PROGRAM_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/deploy/account_custody.so"
);

/// Returns a LiteSVM instance with the account custody program loaded.
pub fn setup() -> LiteSVM {
    let mut svm = LiteSVM::new();
    svm.add_program_from_file(PROGRAM_ID, PROGRAM_PATH)
        .expect("program binary missing, run anchor build first");
    svm
}

/// Creates a new keypair holding [`FUNDED_LAMPORTS`].
pub fn funded_keypair(svm: &mut LiteSVM) -> Keypair {
    let keypair = Keypair::new();
    svm.airdrop(&keypair.pubkey(), FUNDED_LAMPORTS)
        .expect("airdrop failed");
    keypair
}

/// Derives the account PDA of `owner` and its bump.
pub fn account_pda(owner: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[ACCOUNT_SEED, owner.as_ref()], &PROGRAM_ID)
}

/// Derives the vault PDA of `account` and its bump.
pub fn vault_pda(account: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[VAULT_SEED, account.as_ref()], &PROGRAM_ID)
}

/// Derives the PDA of grant `id` of `account` and its bump.
pub fn grant_pda(account: &Pubkey, id: u64) -> (Pubkey, u8) {
    Pubkey::find_program_address(
        &[GRANT_SEED, account.as_ref(), &id.to_le_bytes()],
        &PROGRAM_ID,
    )
}

/// Builds an instruction of the program from its accounts and arguments.
pub fn program_ix(accounts: impl ToAccountMetas, args: impl InstructionData) -> Instruction {
    Instruction {
        program_id: PROGRAM_ID,
        accounts: accounts.to_account_metas(None),
        data: args.data(),
    }
}

/// Signs `ixs` with `payer` as fee payer plus `signers` and sends them.
pub fn send(
    svm: &mut LiteSVM,
    ixs: &[Instruction],
    payer: &Keypair,
    signers: &[&Keypair],
) -> TransactionResult {
    let mut all_signers = vec![payer];
    all_signers.extend_from_slice(signers);
    let tx = Transaction::new_signed_with_payer(
        ixs,
        Some(&payer.pubkey()),
        &all_signers,
        svm.latest_blockhash(),
    );
    let result = svm.send_transaction(tx);
    svm.expire_blockhash();
    result
}

/// An account with two devices.
pub struct Fixture {
    /// Owner, also the first device.
    pub owner: Keypair,
    /// Device that is not the owner.
    pub second_device: Keypair,
    /// Address of the account.
    pub address: Pubkey,
    /// Vault of the account.
    pub vault: Pubkey,
}

/// Creates an account controlled by its owner and a second device.
pub fn account_with_two_devices(svm: &mut LiteSVM) -> Fixture {
    let owner = funded_keypair(svm);
    let second_device = funded_keypair(svm);
    let address = create_account(svm, &owner, vec![owner.pubkey(), second_device.pubkey()]);
    let (vault, _) = vault_pda(&address);
    Fixture {
        owner,
        second_device,
        address,
        vault,
    }
}

/// Builds a `create_account` instruction.
pub fn create_account_ix(owner: &Pubkey, payer: &Pubkey, devices: Vec<Pubkey>) -> Instruction {
    program_ix(
        accounts::CreateAccount {
            owner: *owner,
            payer: *payer,
            account: account_pda(owner).0,
            system_program: system_program::ID,
        },
        instruction::CreateAccount { devices },
    )
}

/// Creates the account of `owner` with `devices`, paid by `owner`.
pub fn create_account(svm: &mut LiteSVM, owner: &Keypair, devices: Vec<Pubkey>) -> Pubkey {
    let ix = create_account_ix(&owner.pubkey(), &owner.pubkey(), devices);
    send(svm, &[ix], owner, &[]).expect("create_account failed");
    account_pda(&owner.pubkey()).0
}

/// Builds a `set_devices` instruction signed by `device`.
pub fn set_devices_ix(device: &Pubkey, account: &Pubkey, devices: Vec<Pubkey>) -> Instruction {
    program_ix(
        accounts::SetDevices {
            device: *device,
            account: *account,
        },
        instruction::SetDevices { devices },
    )
}

/// Builds a `withdraw_sol` instruction signed by `device`.
pub fn withdraw_sol_ix(
    device: &Pubkey,
    account: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    program_ix(
        accounts::WithdrawSol {
            device: *device,
            account: *account,
            vault: vault_pda(account).0,
            destination: *destination,
            system_program: system_program::ID,
        },
        instruction::WithdrawSol { amount },
    )
}

/// Builds a `withdraw_token` instruction signed by `device`.
pub fn withdraw_token_ix(
    device: &Pubkey,
    account: &Pubkey,
    mint: &Pubkey,
    source: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    program_ix(
        accounts::WithdrawToken {
            device: *device,
            account: *account,
            vault: vault_pda(account).0,
            mint: *mint,
            source: *source,
            destination: *destination,
            token_program: TOKEN_PROGRAM_ID,
        },
        instruction::WithdrawToken { amount },
    )
}

/// Builds an `issue_grant` instruction for grant `id`, signed by `device` and paid by `payer`.
pub fn issue_grant_ix(
    device: &Pubkey,
    payer: &Pubkey,
    account: &Pubkey,
    id: u64,
    params: IssueGrantParams,
) -> Instruction {
    program_ix(
        accounts::IssueGrant {
            device: *device,
            payer: *payer,
            account: *account,
            grant: grant_pda(account, id).0,
            system_program: system_program::ID,
        },
        instruction::IssueGrant { params },
    )
}

/// Issues grant `id` of `account` with `params`, signed and paid by `device`.
pub fn issue_grant(
    svm: &mut LiteSVM,
    device: &Keypair,
    account: &Pubkey,
    id: u64,
    params: IssueGrantParams,
) -> Pubkey {
    let ix = issue_grant_ix(&device.pubkey(), &device.pubkey(), account, id, params);
    send(svm, &[ix], device, &[]).expect("issue_grant failed");
    grant_pda(account, id).0
}

/// Builds a `close_grant` instruction signed by `device`.
pub fn close_grant_ix(device: &Pubkey, account: &Pubkey, grant: &Pubkey) -> Instruction {
    program_ix(
        accounts::CloseGrant {
            device: *device,
            account: *account,
            vault: vault_pda(account).0,
            grant: *grant,
        },
        instruction::CloseGrant {},
    )
}

/// Builds a `spend_sol` instruction under `grant`, signed by `grantee`.
pub fn spend_sol_ix(
    grantee: &Pubkey,
    account: &Pubkey,
    grant: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    program_ix(
        accounts::SpendSol {
            grantee: *grantee,
            account: *account,
            vault: vault_pda(account).0,
            grant: *grant,
            destination: *destination,
            system_program: system_program::ID,
        },
        instruction::SpendSol { amount },
    )
}

/// Builds a `spend_token` instruction under `grant`, signed by `grantee`.
pub fn spend_token_ix(
    grantee: &Pubkey,
    account: &Pubkey,
    grant: &Pubkey,
    mint: &Pubkey,
    source: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    program_ix(
        accounts::SpendToken {
            grantee: *grantee,
            account: *account,
            vault: vault_pda(account).0,
            grant: *grant,
            mint: *mint,
            source: *source,
            destination: *destination,
            token_program: TOKEN_PROGRAM_ID,
        },
        instruction::SpendToken { amount },
    )
}

/// Builds a `revoke_all_grants` instruction signed by `device`.
pub fn revoke_all_grants_ix(device: &Pubkey, account: &Pubkey) -> Instruction {
    program_ix(
        accounts::RevokeAllGrants {
            device: *device,
            account: *account,
        },
        instruction::RevokeAllGrants {},
    )
}

/// Reads and deserializes a program account.
pub fn fetch<T: AccountDeserialize>(svm: &LiteSVM, address: &Pubkey) -> T {
    let account = svm.get_account(address).expect("account not found");
    T::try_deserialize(&mut account.data.as_slice()).expect("account data is invalid")
}

/// Copies the account at `source` to `address` with `owner` as owner and
/// `value` written over its data.
pub fn forge_account<T: AccountSerialize>(
    svm: &mut LiteSVM,
    source: &Pubkey,
    address: &Pubkey,
    owner: &Pubkey,
    value: &T,
) {
    let mut account = svm.get_account(source).expect("account not found");
    let mut data = Vec::new();
    value
        .try_serialize(&mut data)
        .expect("serialization failed");
    account.data[..data.len()].copy_from_slice(&data);
    account.owner = *owner;
    svm.set_account(*address, account)
        .expect("set account failed");
}

/// Overwrites the data of the program account at `address` with `value`.
pub fn overwrite_account<T: AccountSerialize>(svm: &mut LiteSVM, address: &Pubkey, value: &T) {
    forge_account(svm, address, address, &PROGRAM_ID, value);
}

/// Returns the lamports held at `address`, zero when it does not exist.
pub fn balance(svm: &LiteSVM, address: &Pubkey) -> u64 {
    svm.get_balance(address).unwrap_or(0)
}

/// Transfers `lamports` from `from` to `to` with a plain system transfer.
pub fn transfer_sol(svm: &mut LiteSVM, from: &Keypair, to: &Pubkey, lamports: u64) {
    let ix = solana_system_interface::instruction::transfer(&from.pubkey(), to, lamports);
    send(svm, &[ix], from, &[]).expect("transfer failed");
}

/// Creates an SPL Token mint with `authority` as mint authority.
pub fn create_mint(svm: &mut LiteSVM, payer: &Keypair, authority: &Pubkey, decimals: u8) -> Pubkey {
    litesvm_token::CreateMint::new(svm, payer)
        .authority(authority)
        .decimals(decimals)
        .send()
        .expect("create mint failed")
}

/// Creates the associated token account of `owner` for `mint`.
pub fn create_ata(svm: &mut LiteSVM, payer: &Keypair, mint: &Pubkey, owner: &Pubkey) -> Pubkey {
    litesvm_token::CreateAssociatedTokenAccount::new(svm, payer, mint)
        .owner(owner)
        .send()
        .expect("create associated token account failed")
}

/// Creates a token account of `mint` owned by `owner` at a new keypair address.
pub fn create_token_account(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &Pubkey,
    owner: &Pubkey,
) -> Pubkey {
    litesvm_token::CreateAccount::new(svm, payer, mint)
        .owner(owner)
        .send()
        .expect("create token account failed")
}

/// Mints `amount` of `mint` into `destination`, signed by the mint `authority`.
pub fn mint_to(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &Pubkey,
    authority: &Keypair,
    destination: &Pubkey,
    amount: u64,
) {
    litesvm_token::MintTo::new(svm, payer, mint, destination, amount)
        .owner(authority)
        .send()
        .expect("mint to failed");
}

/// Creates a mint and deposits `amount` of it to `vault`.
///
/// Returns the mint and the vault token account.
pub fn deposit_tokens(svm: &mut LiteSVM, vault: &Pubkey, amount: u64) -> (Pubkey, Pubkey) {
    let issuer = funded_keypair(svm);
    let mint = create_mint(svm, &issuer, &issuer.pubkey(), 6);
    let vault_ata = create_ata(svm, &issuer, &mint, vault);
    mint_to(svm, &issuer, &mint, &issuer, &vault_ata, amount);
    (mint, vault_ata)
}

/// Creates the Token-2022 associated token account of `owner` for `mint`.
pub fn create_ata_2022(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &Pubkey,
    owner: &Pubkey,
) -> Pubkey {
    litesvm_token::CreateAssociatedTokenAccount::new(svm, payer, mint)
        .owner(owner)
        .token_program_id(&TOKEN_2022_PROGRAM_ID)
        .send()
        .expect("create Token-2022 associated token account failed")
}

/// Creates a Token-2022 mint and deposits `amount` of it to the Token-2022
/// associated token account of `vault`.
///
/// Returns the mint and the vault token account.
pub fn deposit_token_2022(svm: &mut LiteSVM, vault: &Pubkey, amount: u64) -> (Pubkey, Pubkey) {
    let issuer = funded_keypair(svm);
    let mint = Keypair::new();
    let create = solana_system_interface::instruction::create_account(
        &issuer.pubkey(),
        &mint.pubkey(),
        svm.minimum_balance_for_rent_exemption(Mint::LEN),
        Mint::LEN as u64,
        &TOKEN_2022_PROGRAM_ID,
    );
    let initialize = token_2022_instruction::initialize_mint2(
        &TOKEN_2022_PROGRAM_ID,
        &mint.pubkey(),
        &issuer.pubkey(),
        None,
        6,
    )
    .expect("initialize Token-2022 mint failed");
    send(svm, &[create, initialize], &issuer, &[&mint]).expect("create Token-2022 mint failed");
    let vault_ata = create_ata_2022(svm, &issuer, &mint.pubkey(), vault);
    let mint_to = token_2022_instruction::mint_to(
        &TOKEN_2022_PROGRAM_ID,
        &mint.pubkey(),
        &vault_ata,
        &issuer.pubkey(),
        &[],
        amount,
    )
    .expect("Token-2022 mint to failed");
    send(svm, &[mint_to], &issuer, &[]).expect("Token-2022 mint to failed");
    (mint.pubkey(), vault_ata)
}

/// Returns the token amount held by `token_account`.
pub fn token_balance(svm: &LiteSVM, token_account: &Pubkey) -> u64 {
    get_spl_account::<TokenAccount>(svm, token_account)
        .expect("token account not found")
        .amount
}

/// Returns the current unix timestamp of the test clock.
pub fn now(svm: &LiteSVM) -> i64 {
    svm.get_sysvar::<Clock>().unix_timestamp
}

/// Sets the test clock to `unix_timestamp`.
pub fn warp_to(svm: &mut LiteSVM, unix_timestamp: i64) {
    let mut clock = svm.get_sysvar::<Clock>();
    clock.unix_timestamp = unix_timestamp;
    svm.set_sysvar(&clock);
}

/// Asserts that `result` failed with the program error `expected`.
pub fn assert_custody_error(result: TransactionResult, expected: CustodyError) {
    assert_error_code(result, ERROR_CODE_OFFSET + expected as u32);
}

/// Asserts that `result` failed with the Anchor framework error `expected`.
pub fn assert_anchor_error(result: TransactionResult, expected: ErrorCode) {
    assert_error_code(result, expected as u32);
}

/// Asserts that `result` failed with the system program error `expected`.
pub fn assert_system_error(result: TransactionResult, expected: SystemError) {
    assert_error_code(result, expected as u32);
}

/// Asserts that `result` failed with the SPL Token program error `expected`.
pub fn assert_token_error(result: TransactionResult, expected: TokenError) {
    assert_error_code(result, expected as u32);
}

/// Asserts that `result` failed with the transaction level error `expected`.
pub fn assert_transaction_error(result: TransactionResult, expected: TransactionError) {
    match result {
        Err(failed) => assert_eq!(
            failed.err, expected,
            "unexpected error: {:#?}",
            failed.meta.logs
        ),
        Ok(meta) => panic!(
            "expected {expected:?}, transaction succeeded: {:#?}",
            meta.logs
        ),
    }
}

/// Returns the index of `address` among the account keys of a transaction
/// of `ixs` paid by `payer`.
pub fn account_index(ixs: &[Instruction], payer: &Pubkey, address: &Pubkey) -> u8 {
    let tx = Transaction::new_with_payer(ixs, Some(payer));
    let index = tx
        .message
        .account_keys
        .iter()
        .position(|key| key == address)
        .expect("address not in transaction");
    u8::try_from(index).expect("account index out of range")
}

/// Asserts that `result` failed with the custom error `code`.
fn assert_error_code(result: TransactionResult, code: u32) {
    match result {
        Err(failed) => assert!(
            matches!(
                failed.err,
                TransactionError::InstructionError(_, InstructionError::Custom(actual)) if actual == code
            ),
            "expected error {code}, got {:?}: {:#?}",
            failed.err,
            failed.meta.logs
        ),
        Ok(meta) => panic!(
            "expected error {code}, transaction succeeded: {:#?}",
            meta.logs
        ),
    }
}
