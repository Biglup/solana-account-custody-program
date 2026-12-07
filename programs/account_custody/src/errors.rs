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

//! Errors returned by the account custody program.

use anchor_lang::prelude::*;

/// Custom errors of the account custody program.
#[error_code]
pub enum CustodyError {
    /// No device of the account approves the instruction, or a passkey
    /// approval's key is not one of the account's devices.
    #[msg("Signer or passkey is not a device of this account")]
    NotDevice,
    /// The device list has more entries than allowed.
    #[msg("Too many devices")]
    TooManyDevices,
    /// The device list is empty.
    #[msg("At least one device is required")]
    NoDevices,
    /// The device list contains the same key twice.
    #[msg("Duplicate device")]
    DuplicateDevice,
    /// The owner key is not in the device list.
    #[msg("Owner must be one of the devices")]
    OwnerNotDevice,
    /// The signer is not the grantee of the grant.
    #[msg("Signer is not the grantee of this grant")]
    NotGrantee,
    /// The grant was issued under an older account generation.
    #[msg("Grant was revoked")]
    GrantDead,
    /// The grant expiry has passed.
    #[msg("Grant has expired")]
    GrantExpired,
    /// The grant is for a different asset.
    #[msg("Grant is for a different asset")]
    WrongAsset,
    /// The amount is zero.
    #[msg("Amount must be greater than zero")]
    ZeroAmount,
    /// The amount exceeds the grant per call cap.
    #[msg("Amount exceeds the per call cap")]
    PerCallCapExceeded,
    /// The amount exceeds what is left of the grant cap.
    #[msg("Amount exceeds the remaining cap")]
    CapExceeded,
    /// The destination is not in the grant recipient list.
    #[msg("Recipient is not allowed by this grant")]
    RecipientNotAllowed,
    /// The recipient list has more entries than allowed.
    #[msg("Too many recipients")]
    TooManyRecipients,
    /// A grant cap is zero, or the per call cap exceeds the cap.
    #[msg("Caps must be greater than zero and the per call cap at most the cap")]
    InvalidCap,
    /// The grant expiry is not in the future.
    #[msg("Expiry must be in the future")]
    InvalidExpiry,
    /// A token account has a different mint than expected.
    #[msg("Token account mint does not match")]
    WrongMint,
    /// An arithmetic operation overflowed.
    #[msg("Arithmetic overflow")]
    Overflow,
    /// The recipient list contains the same key twice.
    #[msg("Duplicate recipient")]
    DuplicateRecipient,
    /// The program list has more entries than allowed.
    #[msg("Too many programs")]
    TooManyPrograms,
    /// The program list contains the same key twice.
    #[msg("Duplicate program")]
    DuplicateProgram,
    /// A SOL grant lists programs to call.
    #[msg("Only a token grant can allow program calls")]
    CallsNeedTokenGrant,
    /// The program list contains a program that a grant can never allow.
    #[msg("Program cannot be allowed by a grant")]
    ForbiddenProgram,
    /// The called program is not in the grant program list.
    #[msg("Program is not allowed by this grant")]
    ProgramNotAllowed,
    /// A call changed the grant vault or one of its token accounts beyond their balances.
    #[msg("Call changed the grant vault or its token accounts")]
    VaultChanged,
    /// A call took lamports from the grant vault or its token accounts, or
    /// tokens of a mint other than the grant's.
    #[msg("Call moved funds the grant does not cover")]
    UnexpectedOutflow,
    /// A transfer was attempted under a call grant.
    #[msg("A call grant cannot transfer funds")]
    CallGrantCannotTransfer,
    /// A grant vault was funded under a transfer grant.
    #[msg("Only a call grant can be funded")]
    NotCallGrant,
    /// A renewal would turn a transfer grant into a call grant, or the reverse.
    #[msg("Renewal cannot change a grant between transfer and call")]
    GrantKindChanged,
    /// The grant period is negative, or above zero and shorter than the minimum.
    #[msg("Period must be zero or at least 60 seconds")]
    InvalidPeriod,
    /// The threshold is zero or above the approvals the devices can give.
    #[msg("Threshold must be 1 to the approvals the devices can give")]
    InvalidThreshold,
    /// Fewer distinct devices approved than the account's threshold.
    #[msg("Not enough device approvals")]
    NotEnoughApprovals,
    /// A passkey approval was given while the program does not run at the
    /// transaction's top level, or while the current instruction of the
    /// transaction is not one of this program.
    #[msg("Passkey approvals need a top level instruction")]
    PasskeyNotTopLevel,
    /// A passkey approval points at an instruction that is missing or is not
    /// a secp256r1 signature verification.
    #[msg("Passkey approval needs a secp256r1 instruction")]
    PasskeyPrecompileMissing,
    /// The secp256r1 instruction does not verify exactly one signature with
    /// its signature, key and message in its own data.
    #[msg("Secp256r1 instruction must verify one signature from its own data")]
    PasskeyPrecompileInvalid,
    /// The secp256r1 instruction verifies a message that does not end with
    /// the hash of the client data.
    #[msg("Secp256r1 instruction verifies a different message")]
    PasskeyMessageMismatch,
    /// The authenticator data is too short, or its user present flag is
    /// unset.
    #[msg("Authenticator data is too short or lacks the user present flag")]
    PasskeyUserNotPresent,
    /// The client data has no single unambiguous `type` of `webauthn.get` or
    /// no single unambiguous `challenge`.
    #[msg("Client data must hold one webauthn.get type and one challenge")]
    PasskeyClientDataInvalid,
    /// The challenge of the client data is not the challenge of this
    /// instruction, account and nonce.
    #[msg("Passkey challenge does not match this instruction")]
    PasskeyChallengeMismatch,
    /// The instruction carries more passkey approvals than allowed.
    #[msg("Too many passkey approvals")]
    TooManyPasskeys,
    /// The `valid_until` of a passkey approval has passed.
    #[msg("Passkey approval has expired")]
    PasskeyExpired,
    /// The `valid_until` of a passkey approval is further ahead than the
    /// longest validity allowed.
    #[msg("Passkey approval is valid for too long")]
    PasskeyValidityTooLong,
    /// A device call targets this program.
    #[msg("A device call cannot call this program")]
    CallToSelf,
    /// A grant lists both recipients and programs to call.
    #[msg("Only a transfer grant can list recipients")]
    RecipientsNeedTransferGrant,
}
