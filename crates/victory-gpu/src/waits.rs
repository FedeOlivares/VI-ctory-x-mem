#[cfg(windows)]
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) const COMPUTE: u8 = 1;
pub(crate) const DRAWS_NON_PIXEL: u8 = 2;
pub(crate) const DRAWS_PIXEL: u8 = 4;
pub(crate) const DRAWS: u8 = DRAWS_NON_PIXEL | DRAWS_PIXEL;
pub(crate) const SHADERS: u8 = COMPUTE | DRAWS;
pub(crate) const COPIES: u8 = 8;
pub(crate) const CLEARS: u8 = 16;
/// Every kind of GPU work tracked on a [`crate::host::HostList`].
pub(crate) const ALL_WORK: u8 = SHADERS | COPIES | CLEARS;

/// Bit layout inside [`Asked`]:
/// - bits 0..3: shader stages waited for execution (WAR or RAW)
/// - bits 3..6: shader stages with a prior write needing cache visibility (RAW/WAW)
/// - bit 6: `UNNAMED` (sync outside shaders/copy/resolve/clear, e.g. `ALL`)
/// - bit 7: `FINAL` (names indirect arguments final)
/// - bits 8..11: shader stages targeted in `SyncAfter` (`COMPUTE | DRAWS_NON_PIXEL | DRAWS_PIXEL`)
/// - bit 11: `AFTER_OTHER` (`SyncAfter` includes non-shader stages, `ALL`, or `NONE`)
/// - bit 12: `BEFORE_COPY` (`SyncBefore` includes `COPY` or `RESOLVE`)
/// - bit 13: `BEFORE_CLEAR` (`SyncBefore` includes `CLEAR_UNORDERED_ACCESS_VIEW`)
const EXEC_MASK: u16 = SHADERS as u16;
const WRITE_SHIFT: u32 = 3;
const WRITE_MASK: u16 = (SHADERS as u16) << WRITE_SHIFT;
const UNNAMED: u16 = 1 << 6;
/// A barrier of the group names indirect arguments final ([`finals`]).
const FINAL: u16 = 1 << 7;
const AFTER_SHIFT: u32 = 8;
const AFTER_MASK: u16 = (SHADERS as u16) << AFTER_SHIFT;
const AFTER_OTHER: u16 = 1 << 11;
const BEFORE_COPY: u16 = 1 << 12;
const BEFORE_CLEAR: u16 = 1 << 13;
const ASKED_MASK: u16 =
    EXEC_MASK | WRITE_MASK | UNNAMED | FINAL | AFTER_MASK | AFTER_OTHER | BEFORE_COPY | BEFORE_CLEAR;

const GLOBAL: u32 = 0;
const TEXTURE: u32 = 1;
const BUFFER: u32 = 2;
const MOST: u32 = 4096;

#[repr(C)]
struct Group {
    kind: u32,
    count: u32,
    barriers: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Scope {
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Asked(u16);

impl Asked {
    pub(crate) const ALL: Asked = Asked(EXEC_MASK | WRITE_MASK | UNNAMED | AFTER_OTHER);

    pub(crate) unsafe fn of(count: u32, groups: *const u8) -> Asked {
        if groups.is_null() || count > MOST {
            return Asked::ALL;
        }
        let mut asked = 0u16;
        for g in 0..count as usize {
            let group = unsafe { groups.cast::<Group>().add(g).read_unaligned() };
            let stride = match group.kind {
                GLOBAL => 16,
                TEXTURE => 64,
                BUFFER => 40,
                _ => return Asked::ALL,
            };
            if group.count > MOST || (group.count > 0 && group.barriers.is_null()) {
                return Asked::ALL;
            }
            for b in 0..group.count as usize {
                let scope = unsafe {
                    group
                        .barriers
                        .add(b * stride)
                        .cast::<Scope>()
                        .read_unaligned()
                };
                #[cfg(all(windows, feature = "diagnostics"))]
                seen(group.kind, scope);
                asked |= waited(group.kind, scope);
                if group.kind != TEXTURE && finals(scope) {
                    asked |= FINAL;
                }
            }
        }
        Asked(asked)
    }

    pub(crate) fn word(self) -> u64 {
        u64::from(self.0)
    }

    pub(crate) fn from_word(word: u64) -> Asked {
        Asked(word as u16 & ASKED_MASK)
    }

    /// Whether the group names indirect arguments final: a barrier of a
    /// buffer, or of everything, to the indirect-argument access or the
    /// indirect execution's stage, or one that does not say
    /// (`crate::indirect::batch::final_only`).
    pub(crate) fn finals(self) -> bool {
        self.0 & (FINAL | UNNAMED) != 0
    }

    /// All shader stages the group waits for (WAR or RAW/WAW).
    pub(crate) fn stages(self) -> u8 {
        (self.0 & EXEC_MASK) as u8
    }

    /// Shader stages in this group with a prior write needing memory
    /// visibility (RAW/WAW). Zero when every waiting barrier in the group is
    /// a pure write-after-read (WAR) hazard.
    pub(crate) fn writes(self) -> u8 {
        ((self.0 & WRITE_MASK) >> WRITE_SHIFT) as u8
    }

    pub(crate) fn named(self) -> bool {
        self.0 & UNNAMED == 0
    }

    /// Shader stages targeted as `SyncAfter` (`COMPUTE | DRAWS_NON_PIXEL |
    /// DRAWS_PIXEL`), or `SHADERS` when any barrier in the group targets a
    /// non-shader stage (`ALL`, `DRAW`, `EXECUTE_INDIRECT`, `COPY`, `NONE`, etc.).
    pub(crate) fn after_stages(self) -> u8 {
        let stages = ((self.0 & AFTER_MASK) >> AFTER_SHIFT) as u8;
        if self.0 & AFTER_OTHER != 0 || stages == 0 {
            SHADERS
        } else {
            stages
        }
    }

    /// True when any waiting barrier in the group targets non-shader stages
    /// in `SyncAfter` (e.g., `COPY`, `EXECUTE_INDIRECT`, `DRAW`, `ALL`, `NONE`).
    pub(crate) fn after_other(self) -> bool {
        self.0 & AFTER_OTHER != 0
    }

    /// True when every waiting barrier in the group strictly targets
    /// `D3D12_BARRIER_SYNC_COMPUTE_SHADING` as its `SyncAfter`.
    #[allow(dead_code)]
    pub(crate) fn compute_only_after(self) -> bool {
        self.after_stages() == COMPUTE
    }

    /// True when a waiting barrier in the group waits on `COPY` or `RESOLVE`.
    pub(crate) fn before_copy(self) -> bool {
        self.0 & BEFORE_COPY != 0
    }

    /// True when a waiting barrier in the group waits on `CLEAR_UNORDERED_ACCESS_VIEW`.
    pub(crate) fn before_clear(self) -> bool {
        self.0 & BEFORE_CLEAR != 0
    }

    /// True when a waiting barrier in the group waits on `COPY`, `RESOLVE`,
    /// or `CLEAR_UNORDERED_ACCESS_VIEW` (in addition to or instead of shaders).
    pub(crate) fn has_non_shader_before(self) -> bool {
        self.0 & (BEFORE_COPY | BEFORE_CLEAR) != 0
    }
}

/// Whether what comes after `scope`'s barrier may read indirect arguments:
/// the indirect-argument access (0x200), the indirect execution's stage
/// (0x800), or every stage (0x1) with the common access (0), which allows
/// that read.
fn finals(scope: Scope) -> bool {
    const NO_ACCESS: u32 = 0x8000_0000;
    const ARGUMENT: u32 = 0x200;
    const EXECUTE: u32 = 0x800;
    const ALL: u32 = 0x1;
    (scope.access_after != NO_ACCESS && scope.access_after & ARGUMENT != 0)
        || scope.sync_after & EXECUTE != 0
        || (scope.sync_after & ALL != 0 && scope.access_after == 0)
}

fn waited(kind: u32, scope: Scope) -> u16 {
    const NONE: u32 = 0;
    const NO_ACCESS: u32 = 0x8000_0000;
    const UNORDERED: u32 = 0x10;
    // D3D12_BARRIER_SYNC: DRAW=0x2, INPUT_ASSEMBLER=0x4, VERTEX_SHADING=0x8,
    // PIXEL_SHADING=0x10, DEPTH_STENCIL=0x20, RENDER_TARGET=0x40,
    // COMPUTE_SHADING=0x80, EXECUTE_INDIRECT=0x800, ALL_SHADING=0x1000,
    // NON_PIXEL_SHADING=0x2000.
    const NON_PIXEL_DRAW: u32 = 0x2 | 0x4 | 0x8;
    const PIXEL_DRAW: u32 = 0x2 | 0x10 | 0x20 | 0x40;
    const DRAWING: u32 = NON_PIXEL_DRAW | PIXEL_DRAW;
    const COMPUTING: u32 = 0x80 | 0x800;
    const ALL_SHADING: u32 = 0x1000;
    const NON_PIXEL_SHADING: u32 = 0x2000;
    const SHADING: u32 = ALL_SHADING | NON_PIXEL_SHADING;
    const COPY_SYNC: u32 = 0x200 | 0x400; // COPY | RESOLVE
    const CLEAR_SYNC: u32 = 0x4_0000; // CLEAR_UNORDERED_ACCESS_VIEW
    const READS: u32 = 0x1 | 0x2 | 0x4 | 0x40 | 0x80 | 0x200 | 0x800 | 0x2000 | 0x4000 | 0x1_0000;
    if scope.sync_before == NONE || scope.access_before == NO_ACCESS {
        return 0;
    }
    let reads = |access: u32| access != 0 && access & !READS == 0;
    let before_read_only = reads(scope.access_before);
    if before_read_only && (reads(scope.access_after) || scope.access_after == NO_ACCESS) {
        return 0;
    }
    if kind == TEXTURE {
        let unordered =
            |access: u32| access == 0 || (access != NO_ACCESS && access & UNORDERED != 0);
        if !unordered(scope.access_before) && !unordered(scope.access_after) {
            return 0;
        }
    }
    if scope.sync_before & !(DRAWING | COMPUTING | SHADING | COPY_SYNC | CLEAR_SYNC) != 0 {
        return EXEC_MASK | WRITE_MASK | UNNAMED | AFTER_OTHER;
    }
    let mut stages = 0u16;
    if scope.sync_before & (COMPUTING | SHADING) != 0 {
        stages |= u16::from(COMPUTE);
    }
    if scope.sync_before & (NON_PIXEL_DRAW | SHADING) != 0 {
        stages |= u16::from(DRAWS_NON_PIXEL);
    }
    if scope.sync_before & (PIXEL_DRAW | ALL_SHADING) != 0 {
        stages |= u16::from(DRAWS_PIXEL);
    }
    let mut non_shader = 0u16;
    if scope.sync_before & COPY_SYNC != 0 {
        non_shader |= BEFORE_COPY;
    }
    if scope.sync_before & CLEAR_SYNC != 0 {
        non_shader |= BEFORE_CLEAR;
    }
    // Pure shader-only `SyncAfter` bits: VERTEX_SHADING (0x8), PIXEL_SHADING
    // (0x10), COMPUTE_SHADING (0x80), ALL_SHADING (0x1000), NON_PIXEL_SHADING
    // (0x2000). Any other bit (DRAW, IA, DS, RT, COPY, EXECUTE_INDIRECT, ALL,
    // or NONE) routes conservatively to `AFTER_OTHER`.
    const VERTEX_AFTER: u32 = 0x8;
    const PIXEL_AFTER: u32 = 0x10;
    const COMPUTE_AFTER: u32 = 0x80;
    const PURE_SHADER_AFTER: u32 =
        VERTEX_AFTER | PIXEL_AFTER | COMPUTE_AFTER | ALL_SHADING | NON_PIXEL_SHADING;
    let after_bits = if scope.sync_after != 0 && scope.sync_after & !PURE_SHADER_AFTER == 0 {
        let mut a = 0u16;
        if scope.sync_after & (COMPUTE_AFTER | SHADING) != 0 {
            a |= u16::from(COMPUTE);
        }
        if scope.sync_after & (VERTEX_AFTER | SHADING) != 0 {
            a |= u16::from(DRAWS_NON_PIXEL);
        }
        if scope.sync_after & (PIXEL_AFTER | ALL_SHADING) != 0 {
            a |= u16::from(DRAWS_PIXEL);
        }
        a << AFTER_SHIFT
    } else {
        AFTER_OTHER
    };
    if before_read_only {
        // Pure WAR hazard: execution dependency only (no dirty writes).
        stages | non_shader | after_bits
    } else {
        stages | (stages << WRITE_SHIFT) | non_shader | after_bits
    }
}

#[cfg(windows)]
pub(crate) fn precise() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let Some(host) = crate::host::host() else {
            return false;
        };
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
        let known = unsafe {
            host.device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS12,
                (&raw mut options).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>() as u32,
            )
        };
        known.is_ok() && options.EnhancedBarriersSupported.as_bool()
    })
}

#[cfg(windows)]
fn sync_stage_mask(stages: u8) -> D3D12_BARRIER_SYNC {
    if stages & SHADERS == SHADERS {
        return D3D12_BARRIER_SYNC_ALL_SHADING;
    }
    let mut mask = 0;
    if stages & COMPUTE != 0 {
        mask |= D3D12_BARRIER_SYNC_COMPUTE_SHADING.0;
    }
    if stages & DRAWS_NON_PIXEL != 0 {
        mask |= D3D12_BARRIER_SYNC_VERTEX_SHADING.0;
    }
    if stages & DRAWS_PIXEL != 0 {
        mask |= D3D12_BARRIER_SYNC_PIXEL_SHADING.0;
    }
    D3D12_BARRIER_SYNC(mask)
}

#[cfg(windows)]
pub(crate) fn after(stages: u8) -> D3D12_GLOBAL_BARRIER {
    after_to(stages, SHADERS)
}

#[cfg(windows)]
pub(crate) fn after_to(stages: u8, after_stages: u8) -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: sync_stage_mask(stages),
        SyncAfter: sync_stage_mask(after_stages),
        AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    }
}

/// Execution-only WAR barrier for `stages` targeting `after_stages`: waits for
/// prior reads in `stages` to finish without flushing or invalidating L0/L1/L2
/// caches. On RX 7900 XT (`indirect::floor::floor_sizing`) this runs in 0.173 us
/// for compute (vs 0.439 us RAW compute and 1.024 us with shared-WB RAM refill).
#[cfg(windows)]
pub(crate) fn after_war_to(stages: u8, after_stages: u8) -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: sync_stage_mask(stages),
        SyncAfter: sync_stage_mask(after_stages),
        AccessBefore: D3D12_BARRIER_ACCESS_NO_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS_NO_ACCESS,
    }
}

/// Enhanced global barrier for title groups whose `SyncBefore` includes `COPY`,
/// `RESOLVE`, or `CLEAR_UNORDERED_ACCESS_VIEW` (avoiding legacy `ALL_COMMANDS`
/// `UAV_BARRIER` fallbacks and omitting `COPY_DEST` EOP CB/DB flush for pure
/// `CLEAR_UAV` barriers).
#[cfg(windows)]
pub(crate) fn after_non_shader(
    stages: u8,
    before_copy: bool,
    before_clear: bool,
    after_stages: u8,
    after_other: bool,
) -> D3D12_GLOBAL_BARRIER {
    let mut sync_before = sync_stage_mask(stages).0;
    let mut access_before = if stages != 0 || before_clear {
        D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0
    } else {
        0
    };
    if before_copy {
        sync_before |= D3D12_BARRIER_SYNC_COPY.0 | D3D12_BARRIER_SYNC_RESOLVE.0;
        access_before |=
            D3D12_BARRIER_ACCESS_COPY_DEST.0 | D3D12_BARRIER_ACCESS_RESOLVE_DEST.0;
    }
    if before_clear {
        sync_before |= D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0;
    }
    let (sync_after, access_after) = if after_other {
        (
            D3D12_BARRIER_SYNC(
                D3D12_BARRIER_SYNC_ALL_SHADING.0
                    | D3D12_BARRIER_SYNC_INDEX_INPUT.0
                    | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0
                    | D3D12_BARRIER_SYNC_COPY.0
                    | D3D12_BARRIER_SYNC_RESOLVE.0
                    | D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0,
            ),
            D3D12_BARRIER_ACCESS(
                D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0
                    | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0
                    | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0
                    | D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0
                    | D3D12_BARRIER_ACCESS_INDEX_BUFFER.0
                    | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0
                    | D3D12_BARRIER_ACCESS_COPY_SOURCE.0
                    | D3D12_BARRIER_ACCESS_COPY_DEST.0
                    | D3D12_BARRIER_ACCESS_RESOLVE_SOURCE.0
                    | D3D12_BARRIER_ACCESS_RESOLVE_DEST.0,
            ),
        )
    } else {
        (
            sync_stage_mask(after_stages),
            D3D12_BARRIER_ACCESS(
                D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0,
            ),
        )
    };
    D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC(sync_before),
        SyncAfter: sync_after,
        AccessBefore: D3D12_BARRIER_ACCESS(access_before),
        AccessAfter: access_after,
    }
}

/// Compute-only joint barrier between joined parts when the preceding part ran
/// strictly compute shaders (zero draws/copies/clears/twins/uploads): drains
/// only `COMPUTE_SHADING` without triggering CB/DB EOP flushes, while making
/// compute UAV writes visible to any subsequent shader, input, indirect, or
/// copy consumer.
#[cfg(windows)]
pub(crate) const COMPUTE_JOINT: D3D12_GLOBAL_BARRIER = D3D12_GLOBAL_BARRIER {
    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    SyncAfter: D3D12_BARRIER_SYNC(
        D3D12_BARRIER_SYNC_ALL_SHADING.0
            | D3D12_BARRIER_SYNC_INDEX_INPUT.0
            | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0
            | D3D12_BARRIER_SYNC_COPY.0,
    ),
    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    AccessAfter: D3D12_BARRIER_ACCESS(
        D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0
            | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0
            | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0
            | D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0
            | D3D12_BARRIER_ACCESS_INDEX_BUFFER.0
            | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0
            | D3D12_BARRIER_ACCESS_COPY_SOURCE.0
            | D3D12_BARRIER_ACCESS_COPY_DEST.0,
    ),
};

#[cfg(windows)]
pub(crate) const CLAMPED: D3D12_GLOBAL_BARRIER = D3D12_GLOBAL_BARRIER {
    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    SyncAfter: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
};

/// [`CLAMPED`] after a clamp pass that renewed the list's budget: later
/// passes, which charge it, wait for the renewal too.
#[cfg(windows)]
pub(crate) const CLAMPED_RENEWED: D3D12_GLOBAL_BARRIER = D3D12_GLOBAL_BARRIER {
    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    SyncAfter: D3D12_BARRIER_SYNC(
        D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 | D3D12_BARRIER_SYNC_COMPUTE_SHADING.0,
    ),
    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    AccessAfter: D3D12_BARRIER_ACCESS(
        D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0,
    ),
};

/// Compute-only UAV visibility barrier: flushes prior compute UAV stores to L2
/// and invalidates compute SRV/UAV caches without stalling graphics raster/CB/DB.
#[cfg(windows)]
pub(crate) const COMPUTE_UAV: D3D12_GLOBAL_BARRIER = D3D12_GLOBAL_BARRIER {
    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    AccessAfter: D3D12_BARRIER_ACCESS(
        D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0,
    ),
};

/// Compute-to-all-shading UAV visibility barrier (when a graphics shader reads
/// hardware BVH structures written by prior compute builder stages).
#[cfg(windows)]
pub(crate) const COMPUTE_TO_ALL_UAV: D3D12_GLOBAL_BARRIER = D3D12_GLOBAL_BARRIER {
    SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
    SyncAfter: D3D12_BARRIER_SYNC_ALL_SHADING,
    AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
    AccessAfter: D3D12_BARRIER_ACCESS(
        D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0,
    ),
};

/// Release-build counters for title barrier group outcomes:
/// `[0]` WAR execution-only, `[1]` RAW narrowed by `since_wait`, `[2]` skipped
/// (nothing ran or dirty), `[3]` full RAW, `[4]` unnamed (legacy UAV),
/// `[5]` narrowed `SyncAfter` (`< SHADERS`), `[6]` enhanced `COPY`/`RESOLVE`/`CLEAR_UAV`.
#[cfg(windows)]
static OPT_COUNTS: [std::sync::atomic::AtomicU64; 7] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 7];

#[cfg(windows)]
pub(crate) const OPT_WAR: usize = 0;
#[cfg(windows)]
pub(crate) const OPT_NARROWED: usize = 1;
#[cfg(windows)]
pub(crate) const OPT_SKIPPED: usize = 2;
#[cfg(windows)]
pub(crate) const OPT_RAW: usize = 3;
#[cfg(windows)]
pub(crate) const OPT_UNNAMED: usize = 4;
#[cfg(windows)]
pub(crate) const OPT_NARROW_AFTER: usize = 5;
#[cfg(windows)]
pub(crate) const OPT_NON_SHADER: usize = 6;

#[cfg(windows)]
pub(crate) fn count_opt(kind: usize) {
    OPT_COUNTS[kind].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(windows)]
pub(crate) fn opt_line(frames: f64, compute_joints: f64) {
    let c = OPT_COUNTS
        .each_ref()
        .map(|v| v.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    let total: f64 = c[..5].iter().sum::<f64>() + c[OPT_NON_SHADER];
    if total > 0.0 || compute_joints > 0.0 {
        tracing::info!(
            "title barrier groups per frame: {total:.0} (WAR exec-only {:.0}, RAW narrowed {:.0}, skipped {:.0}, full RAW {:.0}, copy/clear {:.0}, unnamed {:.0}; narrow after {:.0}); compute-only joints {:.1}",
            c[OPT_WAR],
            c[OPT_NARROWED],
            c[OPT_SKIPPED],
            c[OPT_RAW],
            c[OPT_NON_SHADER],
            c[OPT_UNNAMED],
            c[OPT_NARROW_AFTER],
            compute_joints
        );
    }
}

#[cfg(windows)]
pub(crate) unsafe fn record(list: &ID3D12GraphicsCommandList7, barrier: &D3D12_GLOBAL_BARRIER) {
    #[cfg(feature = "diagnostics")]
    let _sample = crate::host::rtstamps::sample(|| list, "port: named barrier");
    unsafe {
        list.Barrier(&[D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 {
                pGlobalBarriers: barrier,
            },
        }]);
    }
}

#[cfg(all(windows, feature = "diagnostics"))]
#[derive(Clone, Copy)]
pub(crate) enum Count {
    Groups,
    GroupsNothing,
    GroupsCompute,
    GroupsDraws,
    GroupsUnnamed,
    Syncs,
    ClampsAfterWait,
    ClampsAsRecorded,
}

#[cfg(all(windows, feature = "diagnostics"))]
static COUNTS: [std::sync::atomic::AtomicU64; 8] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 8];

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn count(what: Count) {
    COUNTS[what as usize].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn count_groups(asked: Asked, precise: bool) {
    count(Count::Groups);
    count(match (precise && asked.named(), asked.stages()) {
        (false, _) => Count::GroupsUnnamed,
        (true, 0) => Count::GroupsNothing,
        (true, COMPUTE) => Count::GroupsCompute,
        (true, _) => Count::GroupsDraws,
    });
}

#[cfg(all(windows, feature = "diagnostics"))]
#[cfg(all(windows, feature = "diagnostics"))]
static SEEN: std::sync::Mutex<Option<std::collections::HashMap<(u32, Scope), u64>>> =
    std::sync::Mutex::new(None);

#[cfg(all(windows, feature = "diagnostics"))]
fn seen(kind: u32, scope: Scope) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = seen.get_or_insert_default();
    if seen.len() < 256 || seen.contains_key(&(kind, scope)) {
        *seen.entry((kind, scope)).or_default() += 1;
    }
}

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn line(frames: f64) {
    let c = COUNTS
        .each_ref()
        .map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    if c.iter().all(|&v| v == 0.0) {
        return;
    }
    tracing::info!(
        "waits per frame (precise {}): {:.0} barrier group calls of the title ({:.0} wait for nothing, {:.0} for compute, {:.0} for draws too, {:.0} for every shader), {:.0} pipeline syncs; clamp passes: {:.0} after a wait of their own, {:.0} as recorded",
        precise(),
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        c[6],
        c[7]
    );
    let mut seen: Vec<_> = SEEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .unwrap_or_default()
        .into_iter()
        .collect();
    seen.sort_by_key(|&(shape, count)| {
        (
            std::cmp::Reverse(count),
            shape.0,
            shape.1.sync_before,
            shape.1.access_before,
        )
    });
    let top: Vec<String> = seen
        .iter()
        .take(24)
        .map(|((kind, s), count)| {
            format!(
                "{:.1}x {}{:#x}/{:#x}>{:#x}/{:#x}={}",
                *count as f64 / frames,
                ["global ", "texture ", "buffer "]
                    .get(*kind as usize)
                    .copied()
                    .unwrap_or("? "),
                s.sync_before,
                s.access_before,
                s.sync_after,
                s.access_after,
                waited(*kind, *s)
            )
        })
        .collect();
    tracing::info!(
        "the title's barriers per frame, sync/access before>after=stages waited for: {}",
        top.join("; ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What one group of buffer barriers with these scopes asks for.
    fn asked(scopes: &[[u32; 4]]) -> Asked {
        let mut bytes = vec![0u8; scopes.len() * 40];
        for (i, scope) in scopes.iter().enumerate() {
            for (w, word) in scope.iter().enumerate() {
                bytes[i * 40 + w * 4..][..4].copy_from_slice(&word.to_le_bytes());
            }
        }
        let group = Group {
            kind: BUFFER,
            count: scopes.len() as u32,
            barriers: bytes.as_ptr(),
        };
        // SAFETY: one group whose barriers are `bytes`, 40 bytes each.
        unsafe { Asked::of(1, (&raw const group).cast()) }
    }

    /// A buffer handed from shader writes to the indirect-argument access
    /// names arguments final, and still does after the threaded recorder
    /// carried it as a word; a plain write-after-write barrier does not.
    #[test]
    fn a_group_that_names_arguments_final_says_so_through_a_word() {
        // ALL_SHADING/UNORDERED_ACCESS > EXECUTE_INDIRECT/INDIRECT_ARGUMENT.
        let finals = asked(&[[0x1000, 0x800, 0x10, 0x200]]);
        assert!(finals.finals() && finals.named());
        assert_eq!(finals.stages(), SHADERS);
        let carried = Asked::from_word(finals.word());
        assert_eq!(carried, finals);
        assert!(carried.finals());
        // ALL_SHADING/UNORDERED_ACCESS > ALL_SHADING/UNORDERED_ACCESS.
        let plain = asked(&[[0x1000, 0x1000, 0x10, 0x10]]);
        assert!(!plain.finals() && !Asked::from_word(plain.word()).finals());
        assert_eq!(plain.stages(), SHADERS);
        // One final barrier among others makes the group final.
        assert!(asked(&[[0x1000, 0x1000, 0x10, 0x10], [0x80, 0x800, 0x10, 0x200]]).finals());
        // A group that cannot be read ends batches as before.
        assert!(Asked::ALL.finals() && Asked::from_word(Asked::ALL.word()).finals());
        // Pure WAR (SRV -> UAV) sets exec stages without write stages.
        let war = asked(&[[0x1000, 0x1000, 0x80, 0x10]]);
        assert!(war.named());
        assert_eq!(war.stages(), SHADERS);
        assert_eq!(war.writes(), 0);
        assert_eq!(Asked::from_word(war.word()), war);
        // Mixed WAR + RAW preserves write stages of the RAW barrier.
        let mixed = asked(&[[0x1000, 0x1000, 0x80, 0x10], [0x80, 0x80, 0x10, 0x80]]);
        assert_eq!(mixed.stages(), SHADERS);
        assert_eq!(mixed.writes(), COMPUTE);
        assert_eq!(Asked::from_word(mixed.word()), mixed);
        // NON_PIXEL_SHADING (0x2000) does not wait for pixel shading.
        let np = asked(&[[0x2000, 0x1000, 0x10, 0x80]]);
        assert_eq!(np.stages(), COMPUTE | DRAWS_NON_PIXEL);
        assert_eq!(np.writes(), COMPUTE | DRAWS_NON_PIXEL);
        assert!(!np.compute_only_after());
        assert_eq!(Asked::from_word(np.word()), np);
        // Compute-only SyncAfter (0x80 -> 0x80) stays compute-only through a word.
        let cc = asked(&[[0x80, 0x80, 0x10, 0x80]]);
        assert!(cc.named() && cc.compute_only_after());
        assert_eq!(cc.after_stages(), COMPUTE);
        assert_eq!(Asked::from_word(cc.word()), cc);
        assert!(Asked::from_word(cc.word()).compute_only_after());
        // Adding a pixel SyncAfter barrier widens to COMPUTE | DRAWS_PIXEL (not VERTEX).
        let mixed_after = asked(&[[0x80, 0x80, 0x10, 0x80], [0x80, 0x10, 0x10, 0x80]]);
        assert!(!mixed_after.compute_only_after());
        assert_eq!(mixed_after.after_stages(), COMPUTE | DRAWS_PIXEL);
        assert_eq!(Asked::from_word(mixed_after.word()), mixed_after);
        // NON_PIXEL_SHADING (0x2000) in SyncAfter excludes PIXEL.
        let to_np = asked(&[[0x80, 0x2000, 0x10, 0x80]]);
        assert_eq!(to_np.after_stages(), COMPUTE | DRAWS_NON_PIXEL);
        assert_eq!(Asked::from_word(to_np.word()), to_np);
        // PIXEL_SHADING (0x10) in SyncAfter excludes COMPUTE and VERTEX.
        let to_px = asked(&[[0x80, 0x10, 0x10, 0x80]]);
        assert_eq!(to_px.after_stages(), DRAWS_PIXEL);
        assert_eq!(Asked::from_word(to_px.word()), to_px);
        // Read-only no-op barrier with non-compute sync_after does not widen compute-only.
        let cc_plus_noop = asked(&[[0x80, 0x80, 0x10, 0x80], [0x10, 0x1000, 0x80, 0x80]]);
        assert!(cc_plus_noop.compute_only_after());
        // EXECUTE_INDIRECT (0x800) or ALL (0x1) or NONE (0) widens to SHADERS + after_other.
        assert_eq!(asked(&[[0x80, 0x800, 0x10, 0x200]]).after_stages(), SHADERS);
        assert!(asked(&[[0x80, 0x800, 0x10, 0x200]]).after_other());
        assert_eq!(asked(&[[0x80, 0x1, 0x10, 0x10]]).after_stages(), SHADERS);
        assert_eq!(asked(&[[0x80, 0x0, 0x10, 0x8000_0000]]).after_stages(), SHADERS);
        // COPY (0x200) and CLEAR_UAV (0x40000) stay named instead of UNNAMED legacy UAV.
        let clear = asked(&[[0x4_0000, 0x80, 0x10, 0x10]]);
        assert!(clear.named() && clear.before_clear() && !clear.before_copy());
        assert_eq!(clear.stages(), 0);
        assert_eq!(clear.after_stages(), COMPUTE);
        assert_eq!(Asked::from_word(clear.word()), clear);
        let copy = asked(&[[0x200, 0x1000, 0x400, 0x80]]);
        assert!(copy.named() && copy.before_copy() && !copy.before_clear());
        assert_eq!(copy.after_stages(), SHADERS);
        assert_eq!(Asked::from_word(copy.word()), copy);
        // ALL (0x1) in SyncBefore still falls back to UNNAMED.
        let all = asked(&[[0x1, 0x1, 0x0, 0x0]]);
        assert!(!all.named());
    }
}
