use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Relocation {
    pub address: u32,
    /// Symbol index or section ordinal. Zero for scattered entries.
    pub symbol_index: u32,
    /// A scattered relocation carries a target value in its second word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scattered_value: Option<u32>,
    pub pc_relative: bool,
    pub length: u8,
    pub extern_sym: bool,
    pub reloc_type: RelocationType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelocationType {
    Vanilla,
    Pair,
    SectorDiff,
    LocalSectorDiff,
    PbLazyPtr,
    Branch24,
    Arm64Addend,
    Arm64Subtractor,
    Arm64Branch26,
    Arm64Page21,
    Arm64Pageoff12,
    Arm64GotLoadPage21,
    Arm64GotLoadPageoff12,
    /// Retained for deserializing earlier reports.
    Arm64Pointer,
    Arm64Unsigned,
    Arm64PointerToGot,
    Arm64TlvpLoadPage21,
    Arm64TlvpLoadPageoff12,
    Arm64AuthenticatedPointer,
    X86_64Unsigned,
    X86_64Signed,
    X86_64Branch,
    X86_64GotLoad,
    X86_64Got,
    X86_64Subtractor,
    X86_64Signed1,
    X86_64Signed2,
    X86_64Signed4,
    X86_64Tlv,
    Tlv,
    ThumbBranch22,
    ThumbBranch32,
    ArmHalf,
    ArmHalfSectorDiff,
    Branch14,
    PpcHi16,
    PpcLo16,
    PpcHa16,
    PpcLo14,
    PpcHi16SectorDiff,
    PpcLo16SectorDiff,
    PpcHa16SectorDiff,
    PpcJbsr,
    PpcLo14SectorDiff,
    Unknown(u8),
}
