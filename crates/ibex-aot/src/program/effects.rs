//! @ref LLP 0037.000.000#3 — effects at an operation and on its checked path.
use crate::analyze::{DecodedOp::*, Inst};

/// Location classes overlap conservatively. A computed key can name a field,
/// and an indexed store can touch a typed view's buffer through another alias.
pub struct Locations;

impl Locations {
    pub const FIELDS: u8 = 1;
    pub const PROTOTYPES: u8 = 2;
    pub const INDEXED: u8 = 4;
    pub const CAPTURES: u8 = 8;
    pub const BUFFERS: u8 = 16;
    pub const ALL: u8 = 31;
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Effects {
    pub reads: u8,
    pub writes: u8,
    pub allocates: bool,
    pub collects: bool,
    pub publishes: bool,
    pub calls: bool,
    pub throws: bool,
    pub suspends: bool,
}

impl Effects {
    pub const UNKNOWN: Self = Self {
        reads: Locations::ALL,
        writes: Locations::ALL,
        allocates: true,
        collects: true,
        publishes: true,
        calls: true,
        throws: true,
        suspends: true,
    };

    pub(super) fn include(&mut self, other: Self) -> bool {
        let old = *self;
        self.reads |= other.reads;
        self.writes |= other.writes;
        self.allocates |= other.allocates;
        self.collects |= other.collects;
        self.publishes |= other.publishes;
        self.calls |= other.calls;
        self.throws |= other.throws;
        self.suspends |= other.suspends;
        *self != old
    }

    // The second summary describes successful guarded operations, e.g. an
    // ordinary own-data load. It never describes a getter or a miss helper.
    // Each native lowering must discharge its own guards before using it.
    pub fn of(inst: &Inst) -> (Self, Self) {
        let op = inst.op;
        let mut e = Self::default();
        let mut dynamic = false;
        let fields = Locations::FIELDS | Locations::PROTOTYPES;
        let indexed = fields | Locations::INDEXED | Locations::BUFFERS;
        match op {
            LoadUndef(_)
            | LoadNull(_)
            | LoadTrue(_)
            | LoadFalse(_)
            | LoadZero(_)
            | LoadI8 { .. }
            | LoadI32 { .. }
            | LoadConstF64 { .. }
            | LoadStr { .. }
            | LoadGlobal(_)
            | LoadThis(_)
            | Mov { .. }
            | Not { .. }
            | TypeOf { .. }
            | StrictEq { .. }
            | StrictNeq { .. }
            | JStrictEq { .. }
            | JStrictNeq { .. }
            | JStrictEqI8 { .. }
            | JStrictNeqI8 { .. }
            | JTrue { .. }
            | JFalse { .. }
            | JTypeOf { .. }
            | JNullish { .. }
            | JNotNullish { .. }
            | Jmp { .. }
            | Jmp32 { .. }
            | Ret(_)
            | RetUndef => {}
            Throw(_) | RequireObject { .. } => e.throws = true,
            ThrowError { .. } => {
                e.throws = true;
                e.allocates = true;
                e.collects = true;
            }
            // Even a comparison can invoke ToPrimitive in the general case.
            AddN { .. }
            | SubN { .. }
            | MulN { .. }
            | DivN { .. }
            | AddI8N { .. }
            | BitAndI8N { .. }
            | BitAndU16N { .. }
            | JLessN { .. }
            | JLeN { .. }
            | IncAndJLessN { .. }
            | Add { .. }
            | Sub { .. }
            | Mul { .. }
            | Div { .. }
            | Mod { .. }
            | Neg { .. }
            | BitAnd { .. }
            | BitOr { .. }
            | BitXor { .. }
            | BitNot { .. }
            | Shl { .. }
            | Shr { .. }
            | UShr { .. }
            | ShlI8 { .. }
            | ShrI8 { .. }
            | UShrI8 { .. }
            | Eq { .. }
            | Neq { .. }
            | Lt { .. }
            | Gt { .. }
            | Le { .. }
            | Ge { .. }
            | JLess { .. }
            | IncDec { .. } => dynamic = true,
            GetUpval { .. } | GetUpvals { .. } | LoadCell { .. } => {
                e.reads = Locations::CAPTURES;
            }
            SetClosureUpval { .. } | StoreCell { .. } => {
                e.writes = Locations::CAPTURES;
                e.publishes = true;
            }
            NewObject { .. }
            | NewObjectWithBuffer { .. }
            | NewObjectWithProto { .. }
            | NewArray { .. }
            | NewArrayWithBuffer { .. }
            | NewClosure { .. }
            | NewClosure1 { .. }
            | NewCell { .. }
            | NewRestArray { .. } => {
                e.allocates = true;
                e.collects = true;
                e.throws = true;
                e.reads = Locations::ALL;
            }
            GetById { .. }
            | GetLength { .. }
            | GetGlobalById { .. }
            | GetByVal { .. }
            | GetByIdx { .. } => {
                e.reads = indexed;
                dynamic = true;
            }
            PutById { .. }
            | PutGlobalById { .. }
            | PutOwnBySlot { .. }
            | PutByVal { .. }
            | PutByIdx { .. }
            | ArrayPush { .. } => {
                e.reads = indexed;
                e.writes = indexed;
                e.publishes = true;
                dynamic = true;
            }
            Call0 { .. }
            | Call1 { .. }
            | Call2 { .. }
            | Call3 { .. }
            | Call { .. }
            | CallThis0 { .. }
            | CallThis1 { .. }
            | CallThis2 { .. }
            | CallProp0 { .. }
            | CallProp1 { .. }
            | CallProp2 { .. } => {
                e.calls = true;
                e.throws = true;
                e.suspends = true;
                e.reads = Locations::CAPTURES;
                if matches!(op, CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. }) {
                    e.reads |= indexed;
                }
                dynamic = true;
            }
            CallBuiltin { .. }
            | Construct { .. }
            | IterOpen { .. }
            | IterNext { .. }
            | IterClose { .. }
            | InstanceOf { .. }
            | In { .. }
            | DeleteById { .. }
            | DeleteByVal { .. }
            | DefineOwn { .. } => return (Self::UNKNOWN, Self::UNKNOWN),
        }
        if op.jump_target().is_some_and(|pc| pc <= inst.pc) {
            e.suspends = true;
        }
        (if dynamic { Self::UNKNOWN } else { e }, e)
    }
}
