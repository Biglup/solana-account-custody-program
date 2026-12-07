# 2. Contract calls through grant vaults

- Status: Accepted
- Date: December 2026

## Context and Problem

Under [ADR 0001](0001-a-custom-program-rather-than-existing-ones.md) an
agent can only transfer. Agents also need to trade, for example to swap
one token for another on an exchange, which means calling another
program with the funds' owner as signer.

A call cannot be checked by its instruction data: each program has its
own layout, and a router forwards to further programs. What the program
can check is the state of the signer and its token accounts before and
after the call. That check sees lamports and token accounts. It does not
see a position the signer owns in another program, such as a deposit or
an open order, because its layout is the other program's.

A position is usually controlled by the key that signed to open it. A
later call signed by the same key can then withdraw it, through any
program that allows it.

## Considered Options

1. No calls. Agents only transfer, as in ADR 0001.
2. Calls signed by the vault. A grant lists the programs it may call,
   and each call is checked against the vault's lamports and token
   accounts and the grant's caps.
3. Calls signed by a grant vault, one per grant id. A grant lists the
   programs it may call. Devices fund the grant vault from the vault,
   sweep it back, and call any program with it as signer. Each call is
   checked against the grant vault's lamports and token accounts and the
   grant's caps.

## Decision

Option 3.

Option 1 leaves every trade to a device.

Under option 2 every grant signs with the same vault, so every position
any call opens belongs to the vault. A grantee of one grant can withdraw
a position another grant opened, through any program both list, and the
checks do not see it. A position also holds what left the vault under
another grant's caps, so the caps of one grant do not bound what its
agent can reach.

Under option 3 a grant vault is derived from the account and the grant
id, and only calls under that grant sign for it. A position a call opens
belongs to that grant vault, and no other grant can withdraw it. The
vault never signs a call, so no call reaches the vault's own funds.
Devices decide what each agent works with by funding its grant vault
with `fund_grant`. `sweep_grant_vault` returns tokens and lamports to
the vault, and `device_call` lets a device unwind a position or move
anything else the grant vault holds, with no cap.

## Consequences

- The most a call grant puts at risk is everything its grant vault
  holds, including positions the grant vault owns and anything others
  send to it. The caps bound the net outflow of the grant's mint from
  the grant vault's token accounts on each call.
- A grant is either a transfer grant, with no programs, or a call grant,
  with 1 to 4. A transfer grant cannot call and a call grant cannot
  transfer, so a call grant's agent never reaches the vault.
- Only a token grant can list programs. SOL is traded as wrapped SOL.
- A grant cannot list programs that could act on the grant vault or its
  tokens outside the checks: the system program, SPL Token, Token-2022,
  the associated token account program, the BPF loaders and the custody
  program itself, nor the stake, vote and config programs and the stake
  config account. The list is `FORBIDDEN_PROGRAMS`.
- A grant vault outlives its grant. A device sweeps or unwinds it after
  the grant is closed or revoked.
- The decision adds four instructions to the nine of ADR 0001.
- A trade needs a device to fund the grant vault first, and the output
  stays in the grant vault until a device sweeps it.
- The checks trust a listed program not to trade at a bad price. Within
  the caps, a listed program can return less than a fair amount.
