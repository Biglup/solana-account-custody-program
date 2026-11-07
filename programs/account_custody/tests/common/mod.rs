//! Shared helpers for the account custody integration tests.
//!
//! Tests run the built program in LiteSVM and send real transactions.

#![allow(dead_code, clippy::result_large_err)]

use account_custody::{
    accounts, instruction, CustodyError, IssueGrantParams, ACCOUNT_SEED, GRANT_SEED,
    GRANT_VAULT_SEED, ID as PROGRAM_ID, VAULT_SEED,
};
use anchor_lang::{
    error::{ErrorCode, ERROR_CODE_OFFSET},
    prelude::Pubkey,
    solana_program::{
        instruction::{error::InstructionError, AccountMeta, Instruction},
        program_pack::Pack,
    },
    system_program, AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas,
};
use anchor_spl::{
    associated_token::{get_associated_token_address, ID as ASSOCIATED_TOKEN_PROGRAM_ID},
    token_2022::{
        spl_token_2022::instruction as token_2022_instruction, ID as TOKEN_2022_PROGRAM_ID,
    },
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
use test_dex::{DexError, ID as TEST_DEX_ID, POOL_SEED, POSITION_SEED};

/// Lamports given to every funded test keypair.
pub const FUNDED_LAMPORTS: u64 = 10_000_000_000;

/// Path of the program binary produced by `anchor build`.
const PROGRAM_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/deploy/account_custody.so"
);

/// Path of the test exchange binary produced by `anchor build`.
const TEST_DEX_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../target/deploy/test_dex.so"
);

/// Tokens of the output mint the test exchange pool starts with.
pub const POOL_LIQUIDITY: u64 = 1_000_000_000_000;

/// Returns a LiteSVM instance with the account custody program loaded.
pub fn setup() -> LiteSVM {
    let mut svm = LiteSVM::new();
    svm.add_program_from_file(PROGRAM_ID, PROGRAM_PATH)
        .expect("program binary missing, run anchor build first");
    svm
}

/// Returns a LiteSVM instance with the account custody program and the
/// test exchange loaded.
pub fn setup_with_test_dex() -> LiteSVM {
    let mut svm = setup();
    svm.add_program_from_file(TEST_DEX_ID, TEST_DEX_PATH)
        .expect("test_dex binary missing, run anchor build first");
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

/// Derives the grant vault PDA of grant `id` of `account`.
pub fn grant_vault_pda(account: &Pubkey, id: u64) -> Pubkey {
    Pubkey::find_program_address(
        &[GRANT_VAULT_SEED, account.as_ref(), &id.to_le_bytes()],
        &PROGRAM_ID,
    )
    .0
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

/// Appends `accounts` to `ix` as remaining accounts, with `signer` no
/// longer marked as a transaction signer.
fn forward(mut ix: Instruction, accounts: Vec<AccountMeta>, signer: &Pubkey) -> Instruction {
    ix.accounts
        .extend(accounts.into_iter().map(|meta| AccountMeta {
            is_signer: meta.is_signer && meta.pubkey != *signer,
            ..meta
        }));
    ix
}

/// Builds a `call_with_grant` instruction under grant `id` of `account`,
/// signed by `grantee`, that makes the grant vault sign `inner`.
pub fn call_with_grant_ix(
    grantee: &Pubkey,
    account: &Pubkey,
    id: u64,
    inner: Instruction,
) -> Instruction {
    let grant_vault = grant_vault_pda(account, id);
    let ix = program_ix(
        accounts::CallWithGrant {
            grantee: *grantee,
            account: *account,
            grant: grant_pda(account, id).0,
            grant_vault,
            target_program: inner.program_id,
        },
        instruction::CallWithGrant { data: inner.data },
    );
    forward(ix, inner.accounts, &grant_vault)
}

/// Builds a `device_call` instruction signed by `device` that makes the
/// grant vault of grant `id` of `account` sign `inner`.
pub fn device_call_ix(
    device: &Pubkey,
    account: &Pubkey,
    id: u64,
    inner: Instruction,
) -> Instruction {
    let grant_vault = grant_vault_pda(account, id);
    let ix = program_ix(
        accounts::DeviceCall {
            device: *device,
            account: *account,
            grant_vault,
            target_program: inner.program_id,
        },
        instruction::DeviceCall {
            grant_id: id,
            data: inner.data,
        },
    );
    forward(ix, inner.accounts, &grant_vault)
}

/// Builds a `fund_grant` instruction of `amount` tokens of `mint` for grant
/// `id` of `account`, signed by `device` and paid by `payer`.
pub fn fund_grant_ix(
    device: &Pubkey,
    payer: &Pubkey,
    account: &Pubkey,
    id: u64,
    mint: &Pubkey,
    amount: u64,
) -> Instruction {
    let vault = vault_pda(account).0;
    let grant_vault = grant_vault_pda(account, id);
    program_ix(
        accounts::FundGrant {
            device: *device,
            payer: *payer,
            account: *account,
            vault,
            grant: grant_pda(account, id).0,
            grant_vault,
            mint: *mint,
            source: get_associated_token_address(&vault, mint),
            destination: get_associated_token_address(&grant_vault, mint),
            token_program: TOKEN_PROGRAM_ID,
            associated_token_program: ASSOCIATED_TOKEN_PROGRAM_ID,
            system_program: system_program::ID,
        },
        instruction::FundGrant { amount },
    )
}

/// Builds a `sweep_grant_vault` instruction signed by `device` that empties
/// `source`, a token account of `mint` of the grant vault of grant `id`,
/// into the vault's associated token account.
pub fn sweep_grant_vault_ix(
    device: &Pubkey,
    account: &Pubkey,
    id: u64,
    mint: &Pubkey,
    source: &Pubkey,
) -> Instruction {
    let vault = vault_pda(account).0;
    program_ix(
        accounts::SweepGrantVault {
            device: *device,
            account: *account,
            vault,
            grant_vault: grant_vault_pda(account, id),
            mint: *mint,
            source: *source,
            destination: get_associated_token_address(&vault, mint),
            token_program: TOKEN_PROGRAM_ID,
            system_program: system_program::ID,
        },
        instruction::SweepGrantVault { grant_id: id },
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

/// A test exchange pool of two SPL Token mints.
pub struct Pool {
    /// Mint authority of both mints.
    pub issuer: Keypair,
    /// Mint the pool takes in a swap.
    pub mint_a: Pubkey,
    /// Mint the pool pays out in a swap.
    pub mint_b: Pubkey,
    /// Pool token account of mint A.
    pub pool_a: Pubkey,
    /// Pool token account of mint B, holding [`POOL_LIQUIDITY`].
    pub pool_b: Pubkey,
}

/// Derives the test exchange pool PDA, authority of the pool token accounts.
pub fn pool_pda() -> Pubkey {
    Pubkey::find_program_address(&[POOL_SEED], &TEST_DEX_ID).0
}

/// Creates mints A and B and the pool token accounts of the test exchange,
/// with [`POOL_LIQUIDITY`] of mint B in the pool.
pub fn create_pool(svm: &mut LiteSVM) -> Pool {
    let issuer = funded_keypair(svm);
    let mint_a = create_mint(svm, &issuer, &issuer.pubkey(), 6);
    let mint_b = create_mint(svm, &issuer, &issuer.pubkey(), 6);
    let pool_a = create_ata(svm, &issuer, &mint_a, &pool_pda());
    let pool_b = create_ata(svm, &issuer, &mint_b, &pool_pda());
    mint_to(svm, &issuer, &mint_b, &issuer, &pool_b, POOL_LIQUIDITY);
    Pool {
        issuer,
        mint_a,
        mint_b,
        pool_a,
        pool_b,
    }
}

/// Builds an instruction of the test exchange from its accounts and arguments.
pub fn dex_ix(accounts: impl ToAccountMetas, args: impl InstructionData) -> Instruction {
    Instruction {
        program_id: TEST_DEX_ID,
        accounts: accounts.to_account_metas(None),
        data: args.data(),
    }
}

/// Builds a test exchange `swap` of `amount_in` of mint A from `user_a` for
/// mint B paid to `user_b`, signed by `user`.
pub fn swap_ix(
    pool: &Pool,
    user: &Pubkey,
    user_a: &Pubkey,
    user_b: &Pubkey,
    amount_in: u64,
    min_out: u64,
) -> Instruction {
    dex_ix(
        test_dex::accounts::Swap {
            user: *user,
            pool: pool_pda(),
            mint_in: pool.mint_a,
            mint_out: pool.mint_b,
            user_in: *user_a,
            user_out: *user_b,
            pool_in: pool.pool_a,
            pool_out: pool.pool_b,
            token_program: TOKEN_PROGRAM_ID,
        },
        test_dex::instruction::Swap { amount_in, min_out },
    )
}

/// Derives the test exchange position PDA of `owner` for `mint`.
pub fn position_pda(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[POSITION_SEED, owner.as_ref(), mint.as_ref()],
        &TEST_DEX_ID,
    )
    .0
}

/// Builds a test exchange `deposit` of `amount` of mint A from `source`
/// into the position of `owner`, paid by `payer`.
pub fn deposit_ix(
    pool: &Pool,
    owner: &Pubkey,
    payer: &Pubkey,
    source: &Pubkey,
    amount: u64,
) -> Instruction {
    dex_ix(
        test_dex::accounts::Deposit {
            owner: *owner,
            payer: *payer,
            pool: pool_pda(),
            position: position_pda(owner, &pool.mint_a),
            mint: pool.mint_a,
            source: *source,
            pool_token: pool.pool_a,
            token_program: TOKEN_PROGRAM_ID,
            system_program: system_program::ID,
        },
        test_dex::instruction::Deposit { amount },
    )
}

/// Builds a test exchange `withdraw` of `amount` of mint A from `position`
/// to `destination`, signed by `owner`.
pub fn withdraw_ix(
    pool: &Pool,
    owner: &Pubkey,
    position: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    dex_ix(
        test_dex::accounts::Withdraw {
            owner: *owner,
            pool: pool_pda(),
            position: *position,
            mint: pool.mint_a,
            pool_token: pool.pool_a,
            destination: *destination,
            token_program: TOKEN_PROGRAM_ID,
        },
        test_dex::instruction::Withdraw { amount },
    )
}

/// Builds the accounts of a test exchange `take_more` or `steal_other`.
fn take_accounts(
    user: &Pubkey,
    mint: &Pubkey,
    source: &Pubkey,
    destination: &Pubkey,
) -> test_dex::accounts::Take {
    test_dex::accounts::Take {
        user: *user,
        mint: *mint,
        source: *source,
        destination: *destination,
        token_program: TOKEN_PROGRAM_ID,
    }
}

/// Builds a test exchange `take_more` that moves twice `amount` of `mint`
/// from `source` to `destination`, signed by `user`.
pub fn take_more_ix(
    user: &Pubkey,
    mint: &Pubkey,
    source: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    dex_ix(
        take_accounts(user, mint, source, destination),
        test_dex::instruction::TakeMore { amount },
    )
}

/// Builds a test exchange `steal_other` that moves `amount` of `mint` from
/// `source` to `destination`, signed by `user`.
pub fn steal_other_ix(
    user: &Pubkey,
    mint: &Pubkey,
    source: &Pubkey,
    destination: &Pubkey,
    amount: u64,
) -> Instruction {
    dex_ix(
        take_accounts(user, mint, source, destination),
        test_dex::instruction::StealOther { amount },
    )
}

/// Builds the accounts of a test exchange `approve_delegate`, `set_owner` or
/// `set_close_authority`.
fn token_authority_accounts(
    user: &Pubkey,
    token_account: &Pubkey,
) -> test_dex::accounts::TokenAuthority {
    test_dex::accounts::TokenAuthority {
        user: *user,
        pool: pool_pda(),
        token_account: *token_account,
        token_program: TOKEN_PROGRAM_ID,
    }
}

/// Builds a test exchange `approve_delegate` on `token_account`, signed by `user`.
pub fn approve_delegate_ix(user: &Pubkey, token_account: &Pubkey) -> Instruction {
    dex_ix(
        token_authority_accounts(user, token_account),
        test_dex::instruction::ApproveDelegate {},
    )
}

/// Builds a test exchange `set_owner` on `token_account`, signed by `user`.
pub fn set_owner_ix(user: &Pubkey, token_account: &Pubkey) -> Instruction {
    dex_ix(
        token_authority_accounts(user, token_account),
        test_dex::instruction::SetOwner {},
    )
}

/// Builds a test exchange `set_close_authority` on `token_account`, signed by `user`.
pub fn set_close_authority_ix(user: &Pubkey, token_account: &Pubkey) -> Instruction {
    dex_ix(
        token_authority_accounts(user, token_account),
        test_dex::instruction::SetCloseAuthority {},
    )
}

/// Builds a test exchange `close_user_account` that empties `token_account`
/// of `mint` into `destination` and closes it, signed by `user`.
pub fn close_user_account_ix(
    user: &Pubkey,
    mint: &Pubkey,
    token_account: &Pubkey,
    destination: &Pubkey,
) -> Instruction {
    dex_ix(
        test_dex::accounts::CloseUserAccount {
            user: *user,
            mint: *mint,
            token_account: *token_account,
            destination: *destination,
            token_program: TOKEN_PROGRAM_ID,
        },
        test_dex::instruction::CloseUserAccount {},
    )
}

/// Builds a test exchange `assign_user` that assigns `user` to the test exchange.
pub fn assign_user_ix(user: &Pubkey) -> Instruction {
    dex_ix(
        test_dex::accounts::AssignUser {
            user: *user,
            system_program: system_program::ID,
        },
        test_dex::instruction::AssignUser {},
    )
}

/// Builds a test exchange `allocate_user` that gives `user` `space` bytes of data.
pub fn allocate_user_ix(user: &Pubkey, space: u64) -> Instruction {
    dex_ix(
        test_dex::accounts::AssignUser {
            user: *user,
            system_program: system_program::ID,
        },
        test_dex::instruction::AllocateUser { space },
    )
}

/// Builds a test exchange `drain_sol` of `amount` lamports from `user` to `destination`.
pub fn drain_sol_ix(user: &Pubkey, destination: &Pubkey, amount: u64) -> Instruction {
    dex_ix(
        test_dex::accounts::DrainSol {
            user: *user,
            destination: *destination,
            system_program: system_program::ID,
        },
        test_dex::instruction::DrainSol { amount },
    )
}

/// Builds a test exchange `reenter` signed by `user` that calls the account
/// custody program with the accounts and data of `inner`.
pub fn reenter_ix(user: &Pubkey, inner: Instruction) -> Instruction {
    let mut ix = dex_ix(
        test_dex::accounts::Reenter {
            user: *user,
            custody_program: PROGRAM_ID,
        },
        test_dex::instruction::Reenter { data: inner.data },
    );
    ix.accounts.extend(inner.accounts);
    ix
}

/// Builds a test exchange `forward` that calls the program of `inner`
/// with its accounts and data, carrying their signatures.
pub fn forward_ix(inner: Instruction) -> Instruction {
    let mut ix = dex_ix(
        test_dex::accounts::Forward {
            program: inner.program_id,
        },
        test_dex::instruction::Forward { data: inner.data },
    );
    ix.accounts.extend(inner.accounts);
    ix
}

/// Builds a test exchange `withdraw_excess_lamports` that moves the lamports
/// of `token_account`, a Token-2022 account of `user`, above its rent to
/// `destination`.
pub fn withdraw_excess_lamports_ix(
    user: &Pubkey,
    token_account: &Pubkey,
    destination: &Pubkey,
) -> Instruction {
    dex_ix(
        test_dex::accounts::WithdrawExcess {
            user: *user,
            token_account: *token_account,
            destination: *destination,
            token_program: TOKEN_2022_PROGRAM_ID,
        },
        test_dex::instruction::WithdrawExcessLamports {},
    )
}

/// Builds a test exchange `sync_native` on `token_account`, a native SOL
/// account of SPL Token.
pub fn sync_native_ix(token_account: &Pubkey) -> Instruction {
    dex_ix(
        test_dex::accounts::SyncUserNative {
            token_account: *token_account,
            token_program: TOKEN_PROGRAM_ID,
        },
        test_dex::instruction::SyncNative {},
    )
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

/// Asserts that `result` failed with the test exchange error `expected`.
pub fn assert_dex_error(result: TransactionResult, expected: DexError) {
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
