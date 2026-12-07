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

Any device has full authority over the account. An agent holds a grant:
a permission for one grantee key to move one asset, SOL or one token
mint, out of the vault. A grant is bounded by a per call cap, a remaining cap,
an expiry and a recipient list. A grant with a period refills its
remaining cap to its cap once every period, which gives an agent a
daily or weekly budget. The program checks the grant on every
spend. Any device can renew or close one grant, or revoke every grant
at once.

A grant is one of two kinds. A transfer grant lets the agent transfer
funds from the vault to a recipient. A call grant is a token grant that
lists up to 4 programs. It cannot transfer. Instead the agent calls one
of the listed programs with the grant's own grant vault as signer, and
each call is checked against the same caps. Devices fund a grant vault
from the vault and sweep it back. An agent can never make the vault
itself sign a call, so the most a call grant puts at risk is
everything its grant vault holds, including positions it owns.

## Who can do what

- **Owner key.** Signs the creation and must be a device then. The
  account address is derived from it. Afterwards it is one device like
  any other, and a device can remove it.
- **Any device.** Withdraws SOL and tokens to any destination, replaces
  the devices, issues, renews and closes grants, revokes every grant,
  funds and sweeps grant vaults, and calls any program with a grant
  vault as signer.
- **Grantee.** Spends, or calls under a call grant, within its grant's
  bounds while the grant is live and unexpired.
- **Payer.** Pays the rent of a new account, grant or grant vault token
  account. It may differ from the owner or the device, and gains no
  authority.
- **Anyone.** Deposits SOL or tokens to the vault and reads an
  account's state and grants.

## Accounts

An account uses four kinds of program derived address. The `CustodyAccount`
holds the state: the owner, the devices, the generation and the next
grant id. The vault is a system account with no data. It holds the SOL
and is the authority of the vault's associated token accounts. Each
`Grant` holds the terms of one grant. Each grant id also has a grant
vault, a system account with no data that signs the calls of a call
grant and owns what they hold. It is derived from the account and the
grant id, so devices can still reach it after the grant is closed.

| Address | Seeds |
| --- | --- |
| `CustodyAccount` | `"account"`, owner key |
| Vault | `"vault"`, account key |
| `Grant` | `"grant"`, account key, grant id as a little endian `u64` |
| Grant vault | `"grant_vault"`, account key, grant id as a little endian `u64` |

```mermaid
flowchart LR
    owner["Owner key"]
    device["Device key"]
    grantee["Grantee key"]
    account["CustodyAccount<br/>owner, devices, generation"]
    vault["Vault<br/>SOL, authority of token accounts"]
    ata["Vault token accounts<br/>one per mint"]
    grant["Grant<br/>grantee, asset, caps, period, expiry, recipients, programs"]
    grantVault["Grant vault<br/>signer of calls, authority of its token accounts"]
    owner -- "seeds" --> account
    account -- "seeds" --> vault
    account -- "seeds, with the grant id" --> grant
    account -- "seeds, with the grant id" --> grantVault
    vault -- "owns" --> ata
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
| `create_account` | Owner and payer | Creates the account with 1 to 8 distinct devices, including the owner. |
| `set_devices` | Any device | Replaces the device list with 1 to 8 distinct keys. |
| `withdraw_sol` | Any device | Transfers lamports from the vault to any address. |
| `withdraw_token` | Any device | Transfers tokens from the vault's associated token account to any token account of the same mint. |
| `issue_grant` | Any device and payer | Creates a grant at the account's next grant id, under the current generation, with its first period starting now. |
| `renew_grant` | Any device | Replaces a live grant's caps, period, expiry, recipients and programs, sets its remaining cap to the new cap and starts a new period now. The grant may be expired. It keeps its id, grantee, mint and generation, and stays a transfer grant or a call grant. |
| `close_grant` | Any device | Closes a grant, live or dead, and moves its rent to the vault. |
| `revoke_all_grants` | Any device | Raises the account's generation, which kills every grant issued before. |
| `spend_sol` | Grantee | Transfers lamports from the vault to a system account under a SOL transfer grant. |
| `spend_token` | Grantee | Transfers tokens from the vault's associated token account to a token account of the grant's mint under a token transfer grant. |
| `call_with_grant` | Grantee | Calls a program in the call grant's program list with the grant vault as signer, and lowers the remaining cap by the net outflow of the grant's mint. |
| `fund_grant` | Any device and payer | Transfers tokens of the grant's mint from the vault's associated token account to the grant vault's, which the payer creates if missing. |
| `sweep_grant_vault` | Any device | Moves every token of one mint from a grant vault token account to the vault's associated token account, closes it, and moves the grant vault's lamports to the vault. |
| `device_call` | Any device | Calls any program with a grant vault as signer and no cap, for example to unwind a position an agent opened. |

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

Caps, periods, expiry, recipients, programs, the device list and the
token program are bounded as listed in the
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

## Documentation

- [Overview](docs/overview.md): the problem, actors and authority, the
  grant lifecycle and the bounds.
- [Design](docs/design.md): accounts, seeds, instructions and their checks.
- [Security](docs/security.md): the threat model with the tests that
  cover it, the trust assumptions and the known limitations.
- [ADR 0001](docs/adr/0001-a-custom-program-rather-than-existing-ones.md):
  why a custom program rather than SPL Token delegates, Squads spending
  limits or Swig.
- [ADR 0002](docs/adr/0002-contract-calls-through-grant-vaults.md):
  why contract calls are signed by a grant vault per grant rather than
  by the vault.

## License

[Apache-2.0](LICENSE)
