//! Program-specific errors, mapped to `ProgramError::Custom(code)`.
//! Discriminants are the on-chain custom codes; existing variants must keep
//! their numbers stable.

use pinocchio::program_error::ProgramError;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassbookError {
    /// Instruction tag byte did not match any known instruction.
    InvalidInstruction = 0,
    /// Instruction payload was malformed or too short.
    InvalidInstructionData = 1,
    /// Target account was already initialized.
    AccountAlreadyInitialized = 2,
    /// Target account was expected to be initialized but was not.
    UninitializedAccount = 3,
    /// Account is not owned by the expected program.
    InvalidAccountOwner = 4,
    /// A required signer did not sign.
    MissingRequiredSignature = 5,
    /// Account data layout / discriminator / derivation was invalid.
    InvalidAccountData = 6,
    /// A checked arithmetic operation overflowed.
    ArithmeticOverflow = 7,
    /// An account does not match the identity recorded in the Launch state
    /// (market, escrow, mint, or the OpenPerps program itself).
    LaunchBindingMismatch = 8,
    /// Signer is not the launch creator.
    NotLaunchCreator = 9,
    /// The launch seed is permanently committed (`reclaim_slot == 0`) or the
    /// reclaim slot has not passed yet.
    ReclaimLocked = 10,
    /// The passbook NFT mint is malformed: wrong decimals / supply / mint
    /// authority, or it carries a freeze authority (a freezable passbook could
    /// be griefed, so it is refused outright).
    InvalidPassbookMint = 11,
    /// The signer does not hold the passbook NFT (token account must hold
    /// exactly 1 of the mint and be owned by the signer).
    NotPassbookHolder = 12,
    /// The escrow has nothing to sweep.
    NothingToSweep = 13,
}

impl From<PassbookError> for ProgramError {
    fn from(e: PassbookError) -> Self {
        ProgramError::Custom(e as u32)
    }
}
