//! Errors returned by the account custody program.

use anchor_lang::prelude::*;

/// Custom errors of the account custody program.
#[error_code]
pub enum CustodyError {
    /// The signer is not one of the account's devices.
    #[msg("Signer is not a device of this account")]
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
    /// The threshold is zero, above the number of devices or above the maximum.
    #[msg("Threshold must be 1 to the number of devices, at most 3")]
    InvalidThreshold,
    /// Fewer distinct devices signed than the account's threshold.
    #[msg("Not enough device approvals")]
    NotEnoughApprovals,
}
