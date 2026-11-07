# Solana Account Custody Program

A Solana account in Anchor: one permanent vault address that several
device keys control, with bounded, revocable grants for agents.

> **Status.** The program has no independent audit. Treat it as
> unaudited. It is not deployed to mainnet.

## What it is

The program is the Solana counterpart of the
[Cardano account custody contract](https://github.com/Biglup/cardano-account-custody-contract).
Each user gets one account and one vault. Anyone can deposit SOL or SPL
tokens to the vault. The vault address never changes while the user adds
and removes devices.

Any device has full authority over the account. An agent holds a grant:
a permission for one grantee key to move one asset, SOL or one SPL mint,
out of the vault. A grant is bounded by a per call cap, a remaining cap,
an expiry and a recipient list. The program checks the grant on every
spend. Any device can close one grant, or revoke every grant at once.

An agent can only transfer funds to a recipient. It can never make the
vault call another program.

## Who can do what

- **Owner key.** Signs the creation and must be a device then. The
  account address is derived from it. Afterwards it is one device like
  any other, and a device can remove it.
- **Any device.** Withdraws SOL and tokens to any destination, replaces
  the devices, issues and closes grants, and revokes every grant.
- **Grantee.** Spends within its grant's bounds while the grant is live.
- **Payer.** Pays the rent of a new account or grant. It may differ from
  the owner or the device, and gains no authority.
- **Anyone.** Deposits SOL or SPL tokens to the vault and reads an
  account's state and grants.

## Accounts

An account uses three kinds of program derived address. The `CustodyAccount`
holds the state: the owner, the devices, the generation and the next
grant id. The vault is a system account with no data. It holds the SOL
and is the authority of the vault's associated token accounts. Each
`Grant` holds the terms of one grant.

| Address | Seeds |
| --- | --- |
| `CustodyAccount` | `"account"`, owner key |
| Vault | `"vault"`, account key |
| `Grant` | `"grant"`, account key, grant id as a little endian `u64` |

```mermaid
flowchart LR
    owner["Owner key"]
    device["Device key"]
    grantee["Grantee key"]
    account["CustodyAccount<br/>owner, devices, generation"]
    vault["Vault<br/>SOL, authority of token accounts"]
    ata["Vault token accounts<br/>one per SPL mint"]
    grant["Grant<br/>grantee, asset, caps, expiry, recipients"]
    owner -- "seeds" --> account
    account -- "seeds" --> vault
    account -- "seeds, with the grant id" --> grant
    vault -- "owns" --> ata
    device -- "withdraws, manages devices and grants" --> account
    grantee -- "spends under" --> grant
    grant -- "moves funds out of" --> vault
```

A grant is live while its generation equals the account's generation.
`revoke_all_grants` raises the account's generation, so every grant
issued before it is dead. Closing a grant deletes it and moves its rent
to the vault. The `CustodyAccount` is never closed.

## Instructions

| Instruction | Signer | What it does |
| --- | --- | --- |
| `create_account` | Owner and payer | Creates the account with 1 to 8 distinct devices, including the owner. |
| `set_devices` | Any device | Replaces the device list with 1 to 8 distinct keys. |
| `withdraw_sol` | Any device | Transfers lamports from the vault to any address. |
| `withdraw_token` | Any device | Transfers tokens from the vault's associated token account to any token account of the same mint. |
| `issue_grant` | Any device and payer | Creates a grant at the account's next grant id, under the current generation. |
| `close_grant` | Any device | Closes a grant, live or dead, and moves its rent to the vault. |
| `revoke_all_grants` | Any device | Raises the account's generation, which kills every grant issued before. |
| `spend_sol` | Grantee | Transfers lamports from the vault to a system account under a SOL grant. |
| `spend_token` | Grantee | Transfers tokens from the vault's associated token account to a token account of the grant's mint. |

Errors are listed in the `CustodyError` enum in
[errors.rs](programs/account_custody/src/errors.rs).

## Bounds

| Bound | Value |
| --- | --- |
| Devices per account | 1 to 8, no duplicates |
| Recipients per grant | 0 to 8. An empty list allows any recipient |
| Per call cap and cap at issue | Greater than zero |
| Expiry at issue | Later than the current unix timestamp |
| Spend amount | Greater than zero, at most the per call cap and at most the remaining cap |
| Spend time | At or before the expiry |
| Asset | `spend_sol` needs a SOL grant, `spend_token` a grant for the same mint |

A spend lowers the remaining cap by the amount. Nothing raises it. For
`spend_sol` the recipient is the destination address. For `spend_token`
the recipient is the owner of the destination token account.

Tokens are SPL Token only. Token-2022 mints are rejected.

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

## Relation to the Cardano contract

The [Cardano account custody contract](https://github.com/Biglup/cardano-account-custody-contract)
is an Aiken smart account for AI agents. This program ports its account
model:

| Cardano | Solana |
| --- | --- |
| Account script address | Vault PDA |
| Control UTxO and account state | `CustodyAccount` |
| Grant UTxO | `Grant` |
| Generation that kills older grants | `generation`, raised by `revoke_all_grants` |
| Revoke and sweep a grant | `close_grant` |
| Fee sponsor | Payer |

The Cardano contract runs its rules in a replaceable logic validator. This
program has no per account logic; its instructions are the rules.

v1 leaves out:

- Contract calls. A grant only transfers funds.
- Token-2022 mints.
- Passkey (secp256r1) devices.
- Staking.
- In-place grant renewal. A device closes the grant and issues a new one.

## License

[Apache-2.0](LICENSE)
