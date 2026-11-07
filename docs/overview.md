# Overview

The account custody program gives a user one permanent vault address
that several keys control, and lets the user hand bounded, revocable
spending rights to agents. It is an Anchor program and the Solana
counterpart of the
[Cardano account custody contract](https://github.com/Biglup/cardano-account-custody-contract).

## The problem

A plain Solana wallet ties funds to one key. Losing the key loses the
funds, and rotating it means moving every balance to a new address. A
key also cannot be shared in part: anyone who holds it can spend
everything.

Agents need narrower rights. An agent may pay invoices or settle
subscriptions on the user's behalf. The user wants to cap what it can
move, stop it at a fixed time, restrict where funds go, and cut it off
at once without moving any funds.

The program solves both problems on chain:

- The **vault** address never changes. Funds stay there while the user
  adds and removes **devices**.
- Any device has full authority over the account. Losing one device
  costs nothing while another remains.
- An **agent** holds a **grant**: a permission for one grantee key to
  move one asset, bounded by caps, an expiry and a recipient list. The
  program checks it on every spend, and any device can revoke it in one
  transaction.

## Actors and authority

| Action | Who may do it |
| --- | --- |
| Create the account | The owner key, which must be one of the initial devices |
| Deposit SOL or SPL tokens to the vault | Anyone |
| Withdraw SOL or tokens to any destination | Any device |
| Replace the device list | Any device |
| Issue a grant, close a grant, revoke every grant | Any device |
| Spend within a grant's bounds | The grantee of that grant |
| Pay the rent of a new account or grant, or a transaction fee | Any payer, which gains no authority |
| Read an account's state and grants | Anyone |

The **owner** is the key the account address is derived from. After
creation it is one device like any other, and a device can remove it.

A **grantee** is a key named in a grant. It holds no other authority. A
device that is not the grantee cannot spend under the grant.

A **payer** signs only to pay. It may differ from the owner, the device
or the grantee.

## Grant lifecycle

```mermaid
stateDiagram-v2
    [*] --> Spendable: issue_grant
    Spendable --> Spendable: spend_sol or spend_token
    Spendable --> Expired: clock passes expires_at
    Spendable --> Revoked: revoke_all_grants
    Expired --> Revoked: revoke_all_grants
    Spendable --> Closed: close_grant
    Expired --> Closed: close_grant
    Revoked --> Closed: close_grant
    Closed --> [*]
```

- **Issue.** A device creates the grant at the account's next grant id,
  under the account's current generation, with its full cap remaining.
- **Spend.** The grantee moves funds out of the vault. Each spend lowers
  the remaining cap by the amount. Nothing raises it.
- **Live.** A grant is live while its generation equals the account's
  generation. Expiry is a separate rule: a live grant is spendable only
  at or before its `expires_at`.
- **Revoke.** `revoke_all_grants` raises the account's generation. Every
  grant issued before it is dead at once, whatever its id.
- **Close.** `close_grant` deletes one grant, live or not, and moves its
  rent to the vault. The grant id is never issued again.

A grant cannot be changed after issue. To change its terms, a device
closes it and issues a new one.

## Bounds

| Bound | Value |
| --- | --- |
| Devices per account | 1 to 8, no duplicates |
| Recipients per grant | 0 to 8, no duplicates. An empty list allows any recipient |
| Programs per grant | 0 to 4, no duplicates. An empty list allows no calls. Only a token grant may list programs |
| Forbidden programs | A grant cannot list the system program, SPL Token, Token-2022, the associated token account program, the BPF loaders or the custody program itself |
| Per call cap and cap at issue | Greater than zero. The per call cap must not exceed the cap |
| Expiry at issue | Later than the current unix timestamp |
| Spend amount | Greater than zero, at most the per call cap and at most the remaining cap |
| Spend time | At or before the expiry |
| Asset | `spend_sol` needs a SOL grant, `spend_token` a grant for the same mint |
| Recipient | For `spend_sol` the destination address, for `spend_token` the owner of the destination token account |
| Token program | SPL Token only. `withdraw_token` and `spend_token` refuse Token-2022 mints and token accounts |

## Further reading

- [Design](design.md): accounts, seeds, instructions and the mapping
  from the Cardano contract.
- [Security](security.md): the threat model, the trust assumptions and
  the known limitations.
