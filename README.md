# Solana Account Custody Program

A Solana account in Anchor: one permanent vault address that several
device keys control, with bounded, revocable grants for agents.

> **Status.** The program has no independent audit. Treat it as
> unaudited. It is not deployed to mainnet.

## What it is

The program is the Solana counterpart of the
[Cardano account custody contract](https://github.com/Biglup/cardano-account-custody-contract).
Each user gets one account and one vault. Anyone can deposit SOL or
tokens of SPL Token or Token-2022 to the vault. The vault address never
changes while the user adds and removes devices.

A device is a Solana key or a passkey (WebAuthn, P-256), so a user can
control the account from a phone or a browser, with or without a Solana
key. An account needs a threshold of its devices to approve each
sensitive instruction: withdrawals, device changes, issuing and renewing
grants, funding grant vaults, device calls and staking. Any one device
can close a grant, revoke every grant or sweep a grant vault, so
stopping agents and recovering funds never waits for a quorum. An agent
holds a grant: a permission for one grantee key to move one asset, SOL
or one token mint, out of the vault. A grant is bounded by a per call
cap, a remaining cap, an expiry and a recipient list. A grant with a
period refills its remaining cap to its cap once every period, which
gives an agent a daily or weekly budget. The program checks the grant on
every spend. The threshold of devices can renew a grant, and any one
device can close one grant or revoke every grant at once.

A grant is one of two kinds. A transfer grant lets the agent transfer
funds from the vault to a recipient. A call grant is a token grant that
lists up to 4 programs and no recipients. It cannot transfer. Instead
the agent calls one of the listed programs with the grant's own grant
vault as signer, and each call is checked against the same caps. Devices
fund a grant vault from the vault and sweep it back. An agent can never
make the vault itself sign a call, so the most a call grant puts at risk
is everything its grant vault holds, including positions it owns.

The devices can stake the vault's SOL to earn rewards. Each stake
account is derived from the account and an index, is funded from the
vault and has the vault as staker and withdrawer, so only the threshold
of devices can withdraw its SOL, always back to the vault. The devices
deactivate it, and so can anyone once its validator has missed votes for
5 epochs. The stake program's own rules decide when stake activates and
cools down.

## Who can do what

- **Owner key.** A Solana key. Signs the creation and must be a device
  then. The account address is derived from it. Afterwards it is one
  device like any other, and the threshold of devices can remove it.
- **Threshold of devices.** Withdraws SOL and tokens to any destination,
  replaces the devices and the threshold, issues and renews grants,
  funds grant vaults, calls any program with a grant vault as signer,
  and stakes the vault's SOL, deactivates the stake and withdraws it
  back to the vault.
- **Any one device.** Closes a grant, revokes every grant and sweeps a
  grant vault back to the vault, whatever the threshold.
- **Grantee.** Spends, or calls under a call grant, within its grant's
  bounds while the grant is live and unexpired.
- **Payer.** Pays the rent of a new account, grant or grant vault token
  account, and the fees. It may differ from the owner or the device, and
  gains no authority.
- **Anyone.** Deposits SOL or tokens to the vault and reads an
  account's state and grants.

## Accounts

An account uses five kinds of program derived address. The
`CustodyAccount` holds the state: the owner, the devices, the threshold,
the generation, the next grant id and the passkey nonce. The vault is a
system account with no data. It holds the SOL and is the authority of
the vault's associated token accounts. Each `Grant` holds the terms of
one grant. Each grant id also has a grant vault, a system account with
no data that signs the calls of a call grant and owns what they hold. It
is derived from the account and the grant id, so devices can still reach
it after the grant is closed. Each stake account is owned by the stake
program, with the vault as staker and withdrawer, at an address derived
from the account and a stake index the devices choose.

| Address | Seeds |
| --- | --- |
| `CustodyAccount` | `"account"`, owner key |
| Vault | `"vault"`, account key |
| `Grant` | `"grant"`, account key, grant id as a little endian `u64` |
| Grant vault | `"grant_vault"`, account key, grant id as a little endian `u64` |
| Stake account | `"stake"`, account key, stake index as a little endian `u32` |

```mermaid
flowchart LR
    owner["Owner key"]
    device["Device key"]
    grantee["Grantee key"]
    account["CustodyAccount<br/>owner, devices, threshold, generation"]
    vault["Vault<br/>SOL, authority of token accounts"]
    ata["Vault token accounts<br/>one per mint"]
    grant["Grant<br/>grantee, asset, caps, period, expiry, recipients, programs"]
    grantVault["Grant vault<br/>signer of calls, authority of its token accounts"]
    stake["Stake accounts<br/>one per index, staker and withdrawer: vault"]
    owner -- "seeds" --> account
    account -- "seeds" --> vault
    account -- "seeds, with the grant id" --> grant
    account -- "seeds, with the grant id" --> grantVault
    vault -- "owns" --> ata
    vault -- "stakes and withdraws" --> stake
    device -- "withdraws, manages devices and grants" --> account
    device -- "funds and sweeps" --> grantVault
    grantee -- "spends or calls under" --> grant
    grant -- "transfer grant: moves funds out of" --> vault
    grant -- "call grant: calls with" --> grantVault
```

A grant is live while its generation equals the account's generation.
`revoke_all_grants` raises the account's generation, so every grant
issued before it is dead. Expiry is a separate rule: a live grant can
be spent only at or before its expiry. Closing a grant deletes it and
moves its rent to the vault. The `CustodyAccount` is never closed.

## Instructions

| Instruction | Signer | What it does |
| --- | --- | --- |
| `create_account` | Owner and payer | Creates the account with 1 to 8 distinct devices, including the owner as a Solana key, and a threshold of 1 to the approvals the devices can give. |
| `set_devices` | Threshold of devices | Replaces the device list with 1 to 8 distinct devices and the threshold with 1 to the approvals the new devices can give. |
| `withdraw_sol` | Threshold of devices | Transfers lamports from the vault to any address. |
| `withdraw_token` | Threshold of devices | Transfers tokens from the vault's associated token account to any token account of the same mint. |
| `issue_grant` | Threshold of devices and payer | Creates a grant at the account's next grant id, under the current generation, with its first period starting now. |
| `renew_grant` | Threshold of devices | Replaces a live grant's caps, period, expiry, recipients and programs, sets its remaining cap to the new cap and starts a new period now. The grant may be expired. It keeps its id, grantee, mint and generation, and stays a transfer grant or a call grant. |
| `close_grant` | Any one device | Closes a grant, live or dead, and moves its rent to the vault. |
| `revoke_all_grants` | Any one device | Raises the account's generation, which kills every grant issued before. |
| `spend_sol` | Grantee | Transfers lamports from the vault to a system account under a SOL transfer grant. |
| `spend_token` | Grantee | Transfers tokens from the vault's associated token account to a token account of the grant's mint under a token transfer grant. |
| `call_with_grant` | Grantee | Calls a program in the call grant's program list with the grant vault as signer, and lowers the remaining cap by the net outflow of the grant's mint. |
| `fund_grant` | Threshold of devices and payer | Transfers tokens of the grant's mint from the vault's associated token account to the grant vault's, which the payer creates if missing. |
| `sweep_grant_vault` | Any one device | Moves every token of one mint from a grant vault token account to the vault's associated token account, closes it, and moves the grant vault's lamports to the vault. |
| `device_call` | Threshold of devices | Calls any program with a grant vault as signer and no cap, for example to unwind a position an agent opened. |
| `stake_sol` | Threshold of devices | Creates the stake account at an unused index with the vault as staker and withdrawer, the vault paying what the address lacks of the amount plus its rent exempt reserve, and delegates it to a vote account. |
| `deactivate_stake` | Threshold of devices | Deactivates a stake account of the account. |
| `withdraw_stake` | Threshold of devices | Moves lamports that are neither active nor cooling down from a stake account of the account to the vault. Withdrawing every lamport closes the stake account. |

A device approves an instruction in one of two ways. A Solana key
signs the transaction in one of the instruction's optional signer
slots: `device`, `second_device` and `third_device` for an instruction
that needs the threshold, `device` alone for the others. A passkey signs
a WebAuthn challenge bound to the account, its nonce, the instruction
and its accounts with their signer and writable flags, carried in the instruction's final `passkeys`
argument, and a secp256r1 signature verification instruction in the
same transaction checks the signature. The program counts the distinct
devices that approve: a device that approves twice counts once, and a
signer that is not a device counts for nothing. No approval fails with
`NotDevice`, and fewer than the threshold with `NotEnoughApprovals`.
Approvals never come from the remaining accounts, which stay free for
transfer hook and call accounts. An instruction counts at most 3
Solana key approvals and carries at most 1 passkey approval, since a
second one would not fit the largest instructions in one transaction.
The threshold is at most what the devices can give that way, and at
most 3, so an account of passkeys only has a threshold of 1. A passkey
approval names a `valid_until` at most 10 minutes ahead and works once:
landing any instruction approved by a passkey raises the account's
nonce and voids every other approval made for the old nonce. Each
instruction that takes approvals also takes the instructions sysvar.
The challenge format is in [Design](docs/design.md#passkeys).

A passkey approval carries its client data, and the program takes the
passkey's key and authenticator data from the secp256r1 instruction, so
it adds about 480 bytes to a transaction. Under browser conditions, with
the first device signer paying the fee, every instruction fits a legacy
transaction of 1232 bytes with its largest arguments, with 97 bytes left
for `stake_sol`, 100 for `fund_grant` and 106 for `issue_grant`. Clients
should send passkey approvals as version 0 transactions with an address
lookup table holding the account's static keys. Under realistic worst
cases, an Android app origin or a cross origin frame with compute budget
instructions, `withdraw_sol`, `withdraw_token`, `fund_grant`,
`device_call` and the staking instructions fit with either fee payer,
while the largest `set_devices`, `issue_grant` and `renew_grant`
sometimes need the compute budget instructions left out, a device as fee
payer or a shorter list. No combination locks an account: `set_devices`
can always lower the threshold or shrink the device list in one
transaction. The fee payer must be a funded key. The measured sizes are
in [Design](docs/design.md#transaction-size).

Errors are listed in the `CustodyError` enum in
[errors.rs](programs/account_custody/src/errors.rs).

## Tokens

Every token instruction takes the mint's token program, SPL Token or
Token-2022, and works on the associated token accounts of that program.
For a Token-2022 mint with a transfer fee, the caps count the amount that
leaves the vault, and the recipient receives that amount less the fee.
For a mint with a transfer hook, the caller passes the hook program, its
validation account and the extra accounts it lists as remaining
accounts, and the hook runs on every transfer. A mint's permanent
delegate or freeze authority can move or freeze the vault's tokens
whatever the grants say. Confidential transfers are not supported. The
details are in [Design](docs/design.md#token-programs).

## Bounds

Caps, periods, expiry, recipients, programs, the device list, the
threshold, the token program and staking are bounded as listed in the
[overview](docs/overview.md#bounds).

## Quick start

The toolchain is Rust 1.100.1, pinned in
[rust-toolchain.toml](rust-toolchain.toml), Anchor 1.2.2, pinned in
[Anchor.toml](Anchor.toml), and the Agave Solana CLI.

```sh
anchor build --ignore-keys
cargo test --workspace
```

`anchor build` writes the program to `target/deploy/account_custody.so`.
The tests load it into LiteSVM and send real transactions, so build
before testing. `--ignore-keys` skips the check of the local program
keypair against the program id in `declare_id!`. The keypair is not
checked in, so a fresh checkout generates one that does not match.

The program id is `CcG6jJHBxDhy2VmHBCyM2LQVobA4vCUNyaZbefLZEXdH`.

## TypeScript client

[clients/ts](clients/ts) is a TypeScript client on
[`@solana/kit`](https://github.com/anza-xyz/kit). Its instruction
builders, account decoders, PDA helpers and error codes are generated
from the program's IDL with [Codama](https://github.com/codama-idl/codama),
the client generator the Anchor CLI integrates. The rest is written by
hand:

- `getPasskeyChallenge` computes the challenge exactly as the program
  does, with the account flags of the transaction that carries the
  instruction.
- `getPasskeyApproval` turns a WebAuthn assertion into a passkey approval
  and its secp256r1 instruction, converting the DER signature to a raw low
  S signature, and `withPasskeyApprovals` puts the approval in the
  instruction's `passkeys` argument.
- `getLookupTableAddresses` lists the addresses an address lookup table
  can hold for a version 0 transaction.
- `getCallAccounts` and `withRemainingAccounts` add the accounts of a call
  or a transfer hook.

It needs Node.js 22.18 or later. The tests run the built programs in
LiteSVM, so build first. `npm run generate` regenerates the client after
the IDL changes.

```sh
anchor build --ignore-keys
cd clients/ts
npm ci
npm run lint
npm run typecheck
npm test
```

## Documentation

- [Overview](docs/overview.md): the problem, actors and authority, the
  grant lifecycle and the bounds.
- [Design](docs/design.md): accounts, seeds, instructions and their checks.
- [Security](docs/security.md): the threat model with the tests that
  cover it, the trust assumptions and the known limitations.
- [Deploy](docs/deploy.md): the verifiable build, deploying to devnet,
  the upgrade authority and verifying the deployed binary.
- [ADR 0001](docs/adr/0001-a-custom-program-rather-than-existing-ones.md):
  why a custom program rather than SPL Token delegates, Squads spending
  limits or Swig.
- [ADR 0002](docs/adr/0002-contract-calls-through-grant-vaults.md):
  why contract calls are signed by a grant vault per grant rather than
  by the vault.

## License

[Apache-2.0](LICENSE)
