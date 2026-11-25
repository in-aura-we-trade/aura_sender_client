use core::mem::MaybeUninit;
use core::num::{NonZeroU16, NonZeroU32, NonZeroU64};
use std::sync::Arc;

#[cfg(feature = "proto")]
use proto_rs::proto_message;
use solana_address::Address;
use solana_hash::Hash;
use solana_keypair::{Keypair, Signer};
use solana_message::{AddressLookupTableAccount, Instruction};
use wincode::{SchemaRead, SchemaWrite};

mod inline_vec;
pub use inline_vec::CapacityError as InlineCapacityError;
pub use inline_vec::InlineVec;

pub const MAX_TXN_SIGNERS: usize = 4;
pub const MAX_TXN_PRIORITY_STRATEGIES: usize = 4;

pub const MAX_BASIS_POINTS: u16 = 10_000;

/// A non-zero percentage expressed in basis points, capped at 100%.
///
/// The private representation makes invalid fee strategies unrepresentable
/// through the public API. Wincode and protobuf decoding apply the same check
/// at their respective trust boundaries.
#[repr(transparent)]
#[derive(SchemaWrite, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BasisPoints(NonZeroU16);

impl Default for BasisPoints {
    #[inline]
    fn default() -> Self {
        Self::MAX
    }
}

impl BasisPoints {
    pub const MAX: Self = Self(NonZeroU16::new(MAX_BASIS_POINTS).unwrap());

    #[inline]
    pub const fn new(value: u16) -> Option<Self> {
        if value > MAX_BASIS_POINTS {
            return None;
        }
        match NonZeroU16::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    #[inline]
    pub const fn get(self) -> u16 {
        self.0.get()
    }

    #[inline]
    pub const fn get_nonzero(self) -> NonZeroU16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasisPointsOutOfRange(pub u16);

impl core::fmt::Display for BasisPointsOutOfRange {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "basis points must be in 1..={MAX_BASIS_POINTS}, got {}",
            self.0
        )
    }
}

impl std::error::Error for BasisPointsOutOfRange {}

impl TryFrom<u16> for BasisPoints {
    type Error = BasisPointsOutOfRange;

    #[inline]
    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(BasisPointsOutOfRange(value))
    }
}

impl TryFrom<NonZeroU16> for BasisPoints {
    type Error = BasisPointsOutOfRange;

    #[inline]
    fn try_from(value: NonZeroU16) -> Result<Self, Self::Error> {
        Self::new(value.get()).ok_or(BasisPointsOutOfRange(value.get()))
    }
}

impl From<BasisPoints> for u16 {
    #[inline]
    fn from(value: BasisPoints) -> Self {
        value.get()
    }
}

impl From<BasisPoints> for NonZeroU16 {
    #[inline]
    fn from(value: BasisPoints) -> Self {
        value.get_nonzero()
    }
}

// SAFETY: `read` initializes `dst` exactly on success and delegates the byte
// representation to the previous `NonZeroU16` schema.
unsafe impl<'de, C: wincode::config::ConfigCore> wincode::SchemaRead<'de, C> for BasisPoints {
    type Dst = Self;

    const TYPE_META: wincode::TypeMeta =
        match <NonZeroU16 as wincode::SchemaRead<'de, C>>::TYPE_META {
            wincode::TypeMeta::Dynamic => wincode::TypeMeta::Dynamic,
            wincode::TypeMeta::Static { size, .. } => wincode::TypeMeta::Static {
                size,
                zero_copy: false,
            },
        };

    #[inline]
    fn read(
        reader: impl wincode::io::Reader<'de>,
        dst: &mut MaybeUninit<Self::Dst>,
    ) -> wincode::ReadResult<()> {
        let value = <NonZeroU16 as wincode::SchemaRead<'de, C>>::get(reader)?;
        let value = Self::new(value.get())
            .ok_or_else(|| wincode::error::invalid_value("basis points must be in 1..=10000"))?;
        dst.write(value);
        Ok(())
    }
}

#[cfg(feature = "proto")]
#[inline]
fn basis_points_to_proto(value: &BasisPoints) -> NonZeroU16 {
    value.get_nonzero()
}

#[cfg(feature = "proto")]
#[inline]
fn basis_points_from_proto(value: NonZeroU16) -> Result<BasisPoints, proto_rs::DecodeError> {
    BasisPoints::new(value.get())
        .ok_or_else(|| proto_rs::DecodeError::new("basis points must be in 1..=10000"))
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead)]
pub struct TxnData {
    pub signers: ArhivedSigners,
    pub meta: TxnMeta,
    pub kind: ArchivedTxnKind,
    pub slot: u64,
}

impl ArhivedSigners {
    pub fn new(signers: Vec<Keypair>, payer_idx: u8, tip_payer_idx: u8) -> Self {
        assert!(
            signers.len() <= MAX_TXN_SIGNERS,
            "at most four transaction signers are supported"
        );
        Self {
            signers: signers.into_iter().map(|x| *x.secret_bytes()).collect(),
            payer_idx,
            tip_payer_idx,
        }
    }
}

impl TryFrom<ArhivedSigners> for OwnedSigners {
    fn try_from(value: ArhivedSigners) -> Result<Self, Self::Error> {
        let len = value.signers.len();
        if len > MAX_TXN_SIGNERS {
            return Err("Too many signers");
        }
        let payer = value.payer_idx as usize;
        let tip_payer = value.tip_payer_idx as usize;
        if payer >= len {
            return Err("Bad payer idx");
        }
        if tip_payer >= len {
            return Err("Bad tip_payer idx");
        }
        Ok(Self {
            signers: value
                .signers
                .into_iter()
                .map(Keypair::new_from_array)
                .collect(),
            payer: value.payer_idx as usize,
            tip_payer: value.tip_payer_idx as usize,
        })
    }

    type Error = &'static str;
}

pub struct OwnedSigners {
    pub signers: Vec<Keypair>,
    pub payer: usize,
    pub tip_payer: usize,
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead)]
pub struct ArhivedSigners {
    signers: Vec<[u8; 32]>,
    pub payer_idx: u8,
    pub tip_payer_idx: u8,
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead)]
#[repr(C)]
pub struct TxnMeta {
    /// Read-only account appended to the first transaction instruction.
    /// `None` leaves the instruction accounts unchanged.
    pub include_dont_front: Option<Address>,
    pub max_cu: Option<NonZeroU32>,
    pub max_loaded_data: Option<NonZeroU32>,
    pub max_tip: Option<NonZeroU64>,
    pub max_fee: Option<NonZeroU64>,
    pub max_total: Option<NonZeroU64>,
    pub insts: Vec<Instruction>,
    pub txn_priorities: Vec<TxnPriorityStrat>,
    pub procs: SendProcessors,
    pub recent_blockhash: Hash,
}

pub struct FastTxnMeta {
    pub include_dont_front: Option<Address>,
    pub max_cu: Option<NonZeroU32>,
    pub max_loaded_data: Option<NonZeroU32>,
    pub max_tip: Option<NonZeroU64>,
    pub max_fee: Option<NonZeroU64>,
    pub max_total: Option<NonZeroU64>,
    pub insts: Vec<Instruction>,
    pub txn_priorities: InlineVec<TxnPriorityStrat, MAX_TXN_PRIORITY_STRATEGIES>,
    pub procs: SendProcessors,
    pub recent_blockhash: Hash,
}

impl TryFrom<TxnMeta> for FastTxnMeta {
    type Error = InlineCapacityError;

    fn try_from(value: TxnMeta) -> Result<Self, Self::Error> {
        Ok(Self {
            include_dont_front: value.include_dont_front,
            max_cu: value.max_cu,
            max_loaded_data: value.max_loaded_data,
            max_tip: value.max_tip,
            max_fee: value.max_fee,
            max_total: value.max_total,
            insts: value.insts,
            txn_priorities: InlineVec::try_from_iter(value.txn_priorities)?,
            procs: value.procs,
            recent_blockhash: value.recent_blockhash,
        })
    }
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead, Clone)]
pub struct AuraMeta {
    pub main_endpoint: bool,
    pub revert_endpoint: bool,
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead, Clone)]
pub struct FalconMeta;

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead, Clone)]
pub struct HeliusMeta {
    pub sqwos_only: bool,
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead, Clone)]
pub struct SendProcessors {
    pub jito: bool,
    pub aura: AuraMeta,
    pub bloxroute: bool,
    pub nozomi: bool,
    pub next_block: bool,
    pub slot0: bool,
    pub astra: bool,
    pub block_razor: bool,
    pub node1: bool,
    pub helius: Option<HeliusMeta>,
    pub stellium: bool,
    pub soyas: bool,
    pub falcon: Option<FalconMeta>,
    pub raiden: bool,
    pub circular: bool,
    pub flash_block: bool,
    pub blocksprint: bool,
    pub landx: bool,
    pub manka: bool,
    pub blockrush: bool,
    pub meridian: bool,
}

#[derive(Clone, Copy)]
pub enum SendRoute<'a> {
    JitoRpc,
    Aura(&'a AuraMeta),
    Bloxroute,
    Nozomi,
    NextBlock,
    Slot0,
    Astra,
    BlockRazor,
    Node1,
    LandX,
    Manka,
    BlockRush,
    Helius(&'a HeliusMeta),
    Stellium,
    Soyas,
    Falcon(&'a FalconMeta),
    Raiden,
    Circular,
    FlashBlock,
    Blocksprint,
    Meridian,
}

impl SendProcessors {
    #[inline]
    pub fn is_some(&self) -> bool {
        self.routes().next().is_some()
    }

    #[inline]
    pub fn number(&self) -> usize {
        self.routes().count()
    }

    /// Iterate the requested logical routes in stable dispatch order.
    pub fn routes(&self) -> impl Iterator<Item = SendRoute<'_>> {
        [
            self.aura
                .main_endpoint
                .then_some(SendRoute::Aura(&self.aura))
                .or_else(|| {
                    self.aura
                        .revert_endpoint
                        .then_some(SendRoute::Aura(&self.aura))
                }),
            self.astra.then_some(SendRoute::Astra),
            self.jito.then_some(SendRoute::JitoRpc),
            self.nozomi.then_some(SendRoute::Nozomi),
            self.slot0.then_some(SendRoute::Slot0),
            self.helius.as_ref().map(SendRoute::Helius),
            self.soyas.then_some(SendRoute::Soyas),
            self.node1.then_some(SendRoute::Node1),
            self.landx.then_some(SendRoute::LandX),
            self.manka.then_some(SendRoute::Manka),
            self.next_block.then_some(SendRoute::NextBlock),
            self.block_razor.then_some(SendRoute::BlockRazor),
            self.blockrush.then_some(SendRoute::BlockRush),
            self.falcon.as_ref().map(SendRoute::Falcon),
            self.circular.then_some(SendRoute::Circular),
            self.raiden.then_some(SendRoute::Raiden),
            self.flash_block.then_some(SendRoute::FlashBlock),
            self.blocksprint.then_some(SendRoute::Blocksprint),
            self.meridian.then_some(SendRoute::Meridian),
        ]
        .into_iter()
        .flatten()
    }
}

#[cfg(feature = "proto")]
#[proto_message(proto_path = "protos/aura_sender_types.proto")]
#[derive(SchemaWrite, SchemaRead)]
pub enum TxnPriorityStrat {
    Exact,
    BpsFeeAndExactTip(
        #[proto(
            into = "NonZeroU16",
            into_fn = "basis_points_to_proto",
            try_from_fn = "basis_points_from_proto"
        )]
        BasisPoints,
    ),
    BpsFeeFromTotal(
        #[proto(
            into = "NonZeroU16",
            into_fn = "basis_points_to_proto",
            try_from_fn = "basis_points_from_proto"
        )]
        BasisPoints,
    ),
    MinTipAndFeeRest,
    MinTipAndExactFee,
}

#[cfg(not(feature = "proto"))]
#[derive(SchemaWrite, SchemaRead)]
pub enum TxnPriorityStrat {
    Exact,
    BpsFeeAndExactTip(BasisPoints),
    BpsFeeFromTotal(BasisPoints),
    MinTipAndFeeRest,
    MinTipAndExactFee,
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead)]
pub enum ArchivedTxnKind {
    Legacy,
    Versioned(Vec<AddressLookupTableAccountArchive>),
}

#[cfg_attr(
    feature = "proto",
    proto_message(proto_path = "protos/aura_sender_types.proto")
)]
#[derive(SchemaWrite, SchemaRead, Debug, PartialEq, Eq, Clone)]
pub struct AddressLookupTableAccountArchive {
    pub key: Address,
    pub addresses: Vec<Address>,
}

// Keep the existing Rust API while avoiding proto_rs interpreting the old
// `Archived...` name as its synthetic `Arc...` wrapper during schema generation.
pub type ArchivedAddressLookupTableAccount = AddressLookupTableAccountArchive;

impl From<ArchivedAddressLookupTableAccount> for AddressLookupTableAccount {
    fn from(value: ArchivedAddressLookupTableAccount) -> Self {
        Self {
            key: value.key,
            addresses: value.addresses,
        }
    }
}

pub enum TxnKind {
    Legacy,
    VersionedOne(AddressLookupTableAccount),
    VersionedOneArc(Arc<AddressLookupTableAccount>),
    VersionedMany(Vec<AddressLookupTableAccount>),
    VersionedManyArcVec(Arc<Vec<AddressLookupTableAccount>>),
    VersionedManyArcSlice(Arc<[AddressLookupTableAccount]>),
}

pub struct SignersValidated {
    signers: InlineVec<Arc<Keypair>, MAX_TXN_SIGNERS>,
    payer_idx: u8,
    tip_payer_idx: u8,
    payer_pubkey: Address,
    tip_payer_pubkey: Address,
}

impl SignersValidated {
    pub fn new(signers: Vec<Arc<Keypair>>, payer: Arc<Keypair>, tip_payer: Arc<Keypair>) -> Self {
        let payer_pubkey = payer.pubkey();
        let tip_payer_pubkey = tip_payer.pubkey();
        let signers = InlineVec::try_from_iter(signers)
            .expect("at most four transaction signers are supported");
        let payer_idx = signers
            .iter()
            .position(|signer| signer.pubkey() == payer_pubkey)
            .expect("payer must be present in transaction signers") as u8;
        let tip_payer_idx = signers
            .iter()
            .position(|signer| signer.pubkey() == tip_payer_pubkey)
            .expect("tip payer must be present in transaction signers")
            as u8;
        Self {
            signers,
            payer_idx,
            tip_payer_idx,
            payer_pubkey,
            tip_payer_pubkey,
        }
    }

    #[inline]
    pub fn single(signer: Arc<Keypair>) -> Self {
        let payer_pubkey = signer.pubkey();
        Self {
            signers: InlineVec::one(signer),
            payer_idx: 0,
            tip_payer_idx: 0,
            payer_pubkey,
            tip_payer_pubkey: payer_pubkey,
        }
    }

    pub fn from_inline(
        signers: InlineVec<Arc<Keypair>, MAX_TXN_SIGNERS>,
        payer_idx: u8,
        tip_payer_idx: u8,
    ) -> Result<Self, &'static str> {
        let payer = signers.get(payer_idx as usize).ok_or("Bad payer idx")?;
        let tip_payer = signers
            .get(tip_payer_idx as usize)
            .ok_or("Bad tip_payer idx")?;
        Ok(Self {
            payer_pubkey: payer.pubkey(),
            tip_payer_pubkey: tip_payer.pubkey(),
            signers,
            payer_idx,
            tip_payer_idx,
        })
    }

    #[inline]
    pub fn signers(&self) -> &[Arc<Keypair>] {
        &self.signers
    }
    #[inline]
    pub fn payer(&self) -> &Keypair {
        &self.signers[self.payer_idx as usize]
    }
    #[inline]
    pub fn tip_payer(&self) -> &Keypair {
        &self.signers[self.tip_payer_idx as usize]
    }
    #[inline]
    pub const fn payer_pubkey(&self) -> &Address {
        &self.payer_pubkey
    }
    #[inline]
    pub const fn tip_payer_pubkey(&self) -> &Address {
        &self.tip_payer_pubkey
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basis_points_construction_enforces_range() {
        assert_eq!(BasisPoints::new(0), None);
        assert_eq!(BasisPoints::new(1).map(BasisPoints::get), Some(1));
        assert_eq!(BasisPoints::new(MAX_BASIS_POINTS), Some(BasisPoints::MAX));
        assert_eq!(BasisPoints::new(MAX_BASIS_POINTS + 1), None);
    }

    #[test]
    fn lookup_table_archive_rename_preserves_native_and_proto_wire() {
        #[cfg_attr(feature = "proto", proto_message)]
        #[derive(SchemaWrite)]
        struct OriginalTable {
            key: Address,
            addresses: Vec<Address>,
        }

        #[cfg_attr(feature = "proto", proto_message)]
        #[derive(SchemaWrite)]
        enum OriginalKind {
            Legacy,
            Versioned(Vec<OriginalTable>),
        }

        let key = Address::new_from_array([1; 32]);
        let addresses = vec![Address::new_from_array([2; 32]), Address::new_from_array([3; 32])];
        let old = OriginalKind::Versioned(vec![OriginalTable { key, addresses: addresses.clone() }]);
        // Existing consumers can still construct and pass the original name.
        let current = ArchivedTxnKind::Versioned(vec![ArchivedAddressLookupTableAccount { key, addresses }]);
        assert_eq!(wincode::serialize(&old).unwrap(), wincode::serialize(&current).unwrap());
        assert_eq!(wincode::serialize(&OriginalKind::Legacy).unwrap(), wincode::serialize(&ArchivedTxnKind::Legacy).unwrap());
        #[cfg(feature = "proto")]
        {
            use proto_rs::ProtoEncode;
            assert_eq!(old.encode_to_vec(), current.encode_to_vec());
            assert_eq!(OriginalKind::Legacy.encode_to_vec(), ArchivedTxnKind::Legacy.encode_to_vec());
        }
    }

    #[test]
    fn basis_points_wincode_is_compatible_and_validated() {
        #[derive(SchemaWrite)]
        enum LegacyTxnPriorityStrat {
            Exact,
            BpsFeeAndExactTip(NonZeroU16),
            BpsFeeFromTotal(NonZeroU16),
            MinTipAndFeeRest,
            MinTipAndExactFee,
        }

        let valid_raw = NonZeroU16::new(5_000).unwrap();
        let valid = BasisPoints::new(valid_raw.get()).unwrap();
        assert_eq!(
            wincode::serialize(&valid).unwrap(),
            wincode::serialize(&valid_raw).unwrap()
        );
        assert_eq!(
            wincode::deserialize::<BasisPoints>(&wincode::serialize(&valid_raw).unwrap()).unwrap(),
            valid
        );
        assert_eq!(
            wincode::serialize(&TxnPriorityStrat::BpsFeeFromTotal(valid)).unwrap(),
            wincode::serialize(&LegacyTxnPriorityStrat::BpsFeeFromTotal(valid_raw)).unwrap()
        );

        let invalid_raw = NonZeroU16::new(MAX_BASIS_POINTS + 1).unwrap();
        assert!(
            wincode::deserialize::<BasisPoints>(&wincode::serialize(&invalid_raw).unwrap())
                .is_err()
        );
        assert!(
            wincode::deserialize::<TxnPriorityStrat>(
                &wincode::serialize(&LegacyTxnPriorityStrat::BpsFeeFromTotal(invalid_raw)).unwrap()
            )
            .is_err()
        );

        let _ = (
            LegacyTxnPriorityStrat::Exact,
            LegacyTxnPriorityStrat::BpsFeeAndExactTip(valid_raw),
            LegacyTxnPriorityStrat::MinTipAndFeeRest,
            LegacyTxnPriorityStrat::MinTipAndExactFee,
        );
    }

    #[cfg(feature = "proto")]
    #[test]
    fn priority_strategy_proto_rejects_invalid_basis_points() {
        use proto_rs::ProtoDecode;
        use proto_rs::ProtoEncode;
        use proto_rs::encoding::DecodeContext;

        let valid = TxnPriorityStrat::BpsFeeFromTotal(BasisPoints::MAX);
        assert_eq!(TxnPriorityStrat::encode_to_vec(&valid), [0x18, 0x90, 0x4e]);

        // TxnPriorityStrat.bps_fee_from_total (field 3) with value 10_001.
        let invalid = [0x18, 0x91, 0x4e];
        assert!(TxnPriorityStrat::decode(&invalid[..], DecodeContext::default()).is_err());
    }
}
