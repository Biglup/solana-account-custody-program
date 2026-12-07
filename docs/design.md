# Design

The program is one Anchor program with nine instructions. It stores two
kinds of account and signs for a third. This document describes them,
the checks each instruction makes, and how the design maps to the
Cardano contract. Terms are defined in the [overview](overview.md).
Why a custom program rather than an existing one is recorded in
[ADR 0001](adr/0001-a-custom-program-rather-than-existing-ones.md).

## Accounts

| Account | Kind | Holds |
| --- | --- | --- |
| `CustodyAccount` | Program owned, Anchor account | `owner`, `devices`, `generation`, `next_grant_id`, its bump and the vault bump |
| Vault | System account with no data | The SOL. It is the authority of the vault's associated token accounts |
| `Grant` | Program owned, Anchor account | `account`, `id`, `grantee`, `generation`, `mint`, `per_call_cap`, `remaining`, `expires_at`, `recipients`, `programs`, its bump |
| Vault token account | SPL Token associated token account | The tokens of one mint |

The structs are in [state.rs](../programs/account_custody/src/state.rs).
A `mint` of `None` marks a SOL grant. The vault token accounts are not
created by the program. Anyone can create one with the associated token
account program and deposit to it.

The `CustodyAccount` is never closed. A `Grant` is closed by
`close_grant`. The vault holds no data and is never closed.

## Seeds

Every program address is a PDA of the program. The seed prefixes are in
[constants.rs](../programs/account_custody/src/constants.rs).

| Address | Seeds |
| --- | --- |
| `CustodyAccount` | `"account"`, owner key |
| Vault | `"vault"`, `CustodyAccount` key |
| `Grant` | `"grant"`, `CustodyAccount` key, grant id as a little endian `u64` |
| Vault token account | Associated token account of the vault for the mint |

The owner key fixes the account address, so one key creates at most one
account. The account address fixes the vault, so the vault never moves
while devices change. Both bumps are stored at creation and reused.

`next_grant_id` starts at 0 and rises by one at every issue. A grant is
created only at the address of the account's current `next_grant_id`,
so ids are never reused, even after a grant is closed.

## Instructions

After creation, every instruction checks the `CustodyAccount` against
its seeds and stored bump. Every instruction that names the vault
checks it against the account's vault seeds and stored vault bump.

| Instruction | Signers | Checks | Effect |
| --- | --- | --- | --- |
| `create_account` | Owner, payer | 1 to 8 distinct devices; the owner is among them; no account yet at the owner's address | Creates the account at generation 0 and grant id 0 |
| `set_devices` | Device | Signer is a device; 1 to 8 distinct devices | Replaces the device list |
| `withdraw_sol` | Device | Signer is a device | Transfers lamports from the vault to any address |
| `withdraw_token` | Device | Signer is a device; source is the vault's associated token account for the mint; destination has the same mint | Transfers tokens to the destination |
| `issue_grant` | Device, payer | Signer is a device; grant address derives from `next_grant_id`; both caps greater than zero; the per call cap must not exceed the cap; expiry in the future; at most 8 distinct recipients; at most 4 distinct programs; programs only on a token grant; no forbidden program | Creates the grant under the current generation and raises `next_grant_id` |
| `close_grant` | Device | Signer is a device; the grant's `account` is this account | Deletes the grant and moves its rent to the vault |
| `revoke_all_grants` | Device | Signer is a device | Raises `generation` by one |
| `spend_sol` | Grantee | The grant's `account` is this account; signer is the grantee; the grant is for SOL; destination is a system account; the spend rules | Lowers `remaining` and transfers lamports to the destination |
| `spend_token` | Grantee | The grant's `account` is this account; signer is the grantee; the grant is for this mint; source is the vault's associated token account for the mint; destination has the same mint; the spend rules | Lowers `remaining` and transfers tokens to the destination |

`issue_grant` checks the program list after the recipients, in this
order: at most `MAX_PROGRAMS` entries (`TooManyPrograms`), no duplicates
(`DuplicateProgram`), a non empty list only on a token grant
(`CallsNeedTokenGrant`), and no entry in `FORBIDDEN_PROGRAMS`
(`ForbiddenProgram`). Both constants are in
[constants.rs](../programs/account_custody/src/constants.rs).

The spend rules live in `Grant::spend` and run in this order:

1. The grant's generation equals the account's (`GrantDead`).
2. The current unix timestamp is at or before `expires_at`
   (`GrantExpired`).
3. The amount is greater than zero (`ZeroAmount`).
4. The amount is at most `per_call_cap` (`PerCallCapExceeded`).
5. The recipient list is empty or holds the recipient
   (`RecipientNotAllowed`).
6. The amount is at most `remaining`, which it then lowers
   (`CapExceeded`).

The error names are those of `CustodyError` in
[errors.rs](../programs/account_custody/src/errors.rs). Counters use
checked arithmetic and fail with `Overflow`.

The only programs the program calls are the system program, to create
accounts and transfer SOL, and the SPL Token program, for
`transfer_checked`. Anchor checks both program ids. The vault signs
only these transfers.

## Grant validation

A `Grant` is passed as `Account<Grant>` with `has_one = account`.
Anchor checks its owner and discriminator. It is not checked against
its seeds on a spend or a close.
[Security](security.md#grant-and-account-substitution) explains why
this is sufficient.

## Relation to the Cardano contract

The Cardano contract is three Plutus validators: a permanent proxy that
holds every account's funds, a replaceable logic that holds the rules,
and a per owner stake script that gives each account its own address.
On Solana the split is not needed.

| Cardano | Solana |
| --- | --- |
| Account script address | Vault PDA |
| Proxy, holding funds and pinning the control UTxO | The program, signing for the vault |
| Logic, `logic_v1` | The program's instructions |
| Stake script, deriving the address from the owner | `CustodyAccount` seeds from the owner key |
| Single registration of the stake credential | `init` of the `CustodyAccount`, which fails if it exists |
| Control UTxO and account state | `CustodyAccount` |
| Grant UTxO and grant token | `Grant` |
| Generation that kills older grants | `generation`, raised by `revoke_all_grants` |
| Revoke and sweep a grant | `close_grant` |
| Fee sponsor | Payer |

What is dropped, and why:

- **Logic upgrades.** On Cardano each account names its logic and a
  device can move it to another version. On Solana a program upgrade is
  program wide, decided by the upgrade authority, not per account.
- **The proxy and its token rules.** On Cardano anyone can send a UTxO
  with any datum to the account address, so the proxy authenticates the
  state and grants by tokens. Here the program owns its accounts, and
  Anchor checks the owner and discriminator, so no tokens are needed.
  The vault PDA replaces the script address. Only the program can sign
  for it, and only through the instructions above.
- **The stake script.** It gives each Cardano account its own address
  and reward account. Here the seeds give each owner its own address.
  Staking is out of scope.
- **Fee bound.** On Cardano a grant spend is paid from the account's
  funds, so the fee counts against the grant's caps. On Solana the
  transaction fee is paid by the fee payer, a signer of the transaction.
  The vault never pays a fee, so a grant needs no fee bound.
- **Reserves.** On Cardano they keep an owner transaction from losing an
  input to an agent spend of the same UTxO. A Solana transaction writes
  to accounts instead of consuming UTxOs, so none are needed.

v1 leaves out contract calls, Token-2022 mints, passkey (secp256r1)
devices, staking and in-place grant renewal.
