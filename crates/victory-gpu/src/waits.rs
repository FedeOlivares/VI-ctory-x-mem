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
/// - bits 0..3: shader stages waited for execution (WAR / WAW: subsequent stage writes)
/// - bits 3..6: shader stages with a prior write needing cache visibility (RAW / WAW)
/// - bit 6: `UNNAMED` (sync outside shaders/RT: copy, resolve, clear, all)
/// - bit 7: `FINAL` (names indirect arguments final)
/// - bits 8..11: shader stages consuming the barrier (`SyncAfter` scope)
/// - bit 11: `AFTER_ANY` (`SyncAfter` is `NONE`/release or includes non-shading stages -> `ALL_SHADING`)
/// - bit 12: `AFTER_WRITE` (subsequent access writes, e.g. UAV/COMMON -> `AccessAfter = UNORDERED_ACCESS`)
/// - bit 13: `NON_BUFFER` (at least one waiting barrier had `group.kind != BUFFER`, i.e. GLOBAL or TEXTURE)
const EXEC_MASK: u32 = SHADERS as u32;
const WRITE_SHIFT: u32 = 3;
const WRITE_MASK: u32 = (SHADERS as u32) << WRITE_SHIFT;
const UNNAMED: u32 = 1 << 6;
/// A barrier of the group names indirect arguments final ([`finals`]).
const FINAL: u32 = 1 << 7;
const AFTER_SHIFT: u32 = 8;
const AFTER_MASK: u32 = (SHADERS as u32) << AFTER_SHIFT;
const AFTER_ANY: u32 = 1 << 11;
const AFTER_WRITE: u32 = 1 << 12;
const NON_BUFFER: u32 = 1 << 13;
const ASKED_MASK: u32 =
    EXEC_MASK | WRITE_MASK | UNNAMED | FINAL | AFTER_MASK | AFTER_ANY | AFTER_WRITE | NON_BUFFER;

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
pub(crate) struct Asked(u32);

impl Asked {
    pub(crate) const ALL: Asked =
        Asked(EXEC_MASK | WRITE_MASK | UNNAMED | AFTER_ANY | AFTER_WRITE | NON_BUFFER);

    pub(crate) unsafe fn of(count: u32, groups: *const u8) -> Asked {
        if groups.is_null() || count > MOST {
            return Asked::ALL;
        }
        let mut asked = 0u32;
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
                let ptr = unsafe { group.barriers.add(b * stride) };
                let scope = unsafe { ptr.cast::<Scope>().read_unaligned() };
                #[cfg(all(windows, feature = "diagnostics"))]
                seen(group.kind, scope);
                let w = waited(group.kind, scope);
                asked |= w;
                if w != 0 && group.kind != BUFFER {
                    let needs_rb_wb = if group.kind == TEXTURE {
                        #[cfg(windows)]
                        const _: () =
                            assert!(std::mem::offset_of!(D3D12_TEXTURE_BARRIER, pResource) == 24);
                        // SAFETY: `D3D12_TEXTURE_BARRIER` has stride 64 and `pResource` at offset 24.
                        let res =
                            unsafe { ptr.add(24).cast::<crate::object::This>().read_unaligned() };
                        crate::resource::texture_may_be_renderable(res)
                    } else {
                        true
                    };
                    if needs_rb_wb {
                        asked |= NON_BUFFER;
                    }
                }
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
        Asked(word as u32 & ASKED_MASK)
    }

    /// Whether the group names indirect arguments final: a barrier of a
    /// buffer, or of everything, to the indirect-argument access or the
    /// indirect execution's stage, or one that does not say
    /// (`crate::indirect::batch::final_only`).
    pub(crate) fn finals(self) -> bool {
        self.0 & (FINAL | UNNAMED) != 0
    }

    /// All shader stages the group waits for (WAR, RAW, or WAW).
    pub(crate) fn stages(self) -> u8 {
        ((self.0 & EXEC_MASK) as u8) | self.writes()
    }

    /// Shader stages in this group with an execution dependency because a
    /// subsequent stage writes (WAR or WAW). Zero for pure RAW barriers where
    /// every post-barrier access is read-only (read-after-read is no hazard).
    pub(crate) fn war(self) -> u8 {
        (self.0 & EXEC_MASK) as u8
    }

    /// Shader stages in this group with a prior write needing memory
    /// visibility (RAW/WAW). Zero when every waiting barrier in the group is
    /// a pure write-after-read (WAR) hazard.
    pub(crate) fn writes(self) -> u8 {
        ((self.0 & WRITE_MASK) >> WRITE_SHIFT) as u8
    }

    /// Shader stages that consume this barrier (`SyncAfter` scope). Returns
    /// `SHADERS` (`ALL_SHADING`) for split release barriers (`SyncAfter = NONE`)
    /// or barriers whose `SyncAfter` includes non-shading stages.
    pub(crate) fn after_stages(self) -> u8 {
        if self.0 & AFTER_ANY != 0 {
            return SHADERS;
        }
        let s = ((self.0 & AFTER_MASK) >> AFTER_SHIFT) as u8;
        if s == 0 { SHADERS } else { s }
    }

    /// Whether any post-barrier access in this group writes (needs
    /// `D3D12_BARRIER_ACCESS_UNORDERED_ACCESS` rather than read-only
    /// `D3D12_BARRIER_ACCESS_SHADER_RESOURCE`).
    pub(crate) fn after_writes(self) -> bool {
        self.0 & (AFTER_WRITE | AFTER_ANY) != 0
    }

    pub(crate) fn named(self) -> bool {
        self.0 & UNNAMED == 0
    }

    /// Whether any waiting barrier in this group was `GLOBAL` or `TEXTURE`
    /// (as opposed to purely `BUFFER` barriers).
    pub(crate) fn has_non_buffer(self) -> bool {
        self.0 & (NON_BUFFER | UNNAMED) != 0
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

fn waited(kind: u32, scope: Scope) -> u32 {
    const NONE: u32 = 0;
    const NO_ACCESS: u32 = 0x8000_0000;
    const UNORDERED: u32 = 0x10;
    // D3D12_BARRIER_SYNC: DRAW=0x2, INDEX_INPUT=0x4, VERTEX_SHADING=0x8,
    // PIXEL_SHADING=0x10, DEPTH_STENCIL=0x20, RENDER_TARGET=0x40,
    // COMPUTE_SHADING=0x80, RAYTRACING=0x100, EXECUTE_INDIRECT=0x800,
    // ALL_SHADING=0x1000, NON_PIXEL_SHADING=0x2000,
    // EMIT_RT_POSTBUILD_INFO=0x4000, BUILD_RT_AS=0x800000, COPY_RT_AS=0x1000000.
    const NON_PIXEL_DRAW: u32 = 0x2 | 0x4 | 0x8;
    const PIXEL_DRAW: u32 = 0x2 | 0x10 | 0x20 | 0x40;
    const DRAWING: u32 = NON_PIXEL_DRAW | PIXEL_DRAW;
    const RAYTRACING: u32 = 0x100;
    const RT_COMPUTE: u32 = 0x4000 | 0x80_0000 | 0x100_0000;
    const COMPUTING: u32 = 0x80 | 0x800 | RT_COMPUTE;
    const COMPUTING_AFTER: u32 = 0x80 | RT_COMPUTE;
    const ALL_SHADING: u32 = 0x1000;
    const NON_PIXEL_SHADING: u32 = 0x2000;
    const SHADING: u32 = ALL_SHADING | NON_PIXEL_SHADING | RAYTRACING;
    const READS: u32 = 0x1 | 0x2 | 0x4 | 0x40 | 0x80 | 0x200 | 0x800 | 0x2000 | 0x4000 | 0x1_0000;
    if scope.sync_before == NONE || scope.access_before == NO_ACCESS {
        return 0;
    }
    let reads = |access: u32| access != 0 && access & !READS == 0;
    let before_read_only = reads(scope.access_before);
    let after_read_only = reads(scope.access_after) || scope.access_after == NO_ACCESS;
    if before_read_only && after_read_only {
        return 0;
    }
    if kind == TEXTURE {
        let unordered =
            |access: u32| access == 0 || (access != NO_ACCESS && access & UNORDERED != 0);
        if !unordered(scope.access_before) && !unordered(scope.access_after) {
            return 0;
        }
    }
    if scope.sync_before & !(DRAWING | COMPUTING | SHADING) != 0 {
        return EXEC_MASK | WRITE_MASK | UNNAMED | AFTER_ANY | AFTER_WRITE;
    }
    let mut stages = 0u32;
    if scope.sync_before & (COMPUTING | SHADING) != 0 {
        stages |= u32::from(COMPUTE);
    }
    if scope.sync_before & (NON_PIXEL_DRAW | ALL_SHADING | NON_PIXEL_SHADING) != 0 {
        stages |= u32::from(DRAWS_NON_PIXEL);
    }
    if scope.sync_before & (PIXEL_DRAW | ALL_SHADING | RAYTRACING) != 0 {
        stages |= u32::from(DRAWS_PIXEL);
    }
    let mut after = 0u32;
    if !after_read_only {
        after |= AFTER_WRITE;
    }
    // Split release barriers (`sync_after == NONE` or `access_after == NO_ACCESS`)
    // and barriers naming non-shading stages (e.g. `EXECUTE_INDIRECT`, `COPY`, `ALL`)
    // keep full `ALL_SHADING` scope.
    if scope.sync_after == NONE
        || scope.access_after == NO_ACCESS
        || scope.sync_after & !(0x8 | 0x10 | COMPUTING_AFTER | SHADING) != 0
    {
        after |= AFTER_ANY;
    } else {
        let mut astages = 0u32;
        if scope.sync_after & (COMPUTING_AFTER | SHADING) != 0 {
            astages |= u32::from(COMPUTE);
        }
        if scope.sync_after & (0x8 | ALL_SHADING | NON_PIXEL_SHADING) != 0 {
            astages |= u32::from(DRAWS_NON_PIXEL);
        }
        if scope.sync_after & (0x10 | ALL_SHADING | RAYTRACING) != 0 {
            astages |= u32::from(DRAWS_PIXEL);
        }
        if astages == 0 {
            after |= AFTER_ANY;
        } else {
            after |= astages << AFTER_SHIFT;
        }
    }
    if before_read_only {
        // Pure WAR hazard: execution dependency only (no dirty writes).
        stages | after
    } else if after_read_only {
        // Pure RAW hazard: only prior writing stages (`dirty`) matter; read-only
        // stages in `ran` have no RAR hazard with subsequent read-only accesses.
        (stages << WRITE_SHIFT) | after
    } else {
        // RAW + WAR + WAW (e.g. UAV -> UAV or COMMON).
        stages | (stages << WRITE_SHIFT) | after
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
fn sync_before_mask(stages: u8) -> D3D12_BARRIER_SYNC {
    let mut before = 0;
    if stages & COMPUTE != 0 {
        before |= D3D12_BARRIER_SYNC_COMPUTE_SHADING.0;
    }
    if stages & DRAWS_NON_PIXEL != 0 {
        before |= D3D12_BARRIER_SYNC_VERTEX_SHADING.0;
    }
    if stages & DRAWS_PIXEL != 0 {
        before |= D3D12_BARRIER_SYNC_PIXEL_SHADING.0;
    }
    D3D12_BARRIER_SYNC(before)
}

#[cfg(windows)]
fn sync_after_mask(stages: u8) -> D3D12_BARRIER_SYNC {
    if stages == 0 || (stages & SHADERS) == SHADERS {
        return D3D12_BARRIER_SYNC_ALL_SHADING;
    }
    sync_before_mask(stages)
}

#[cfg(windows)]
pub(crate) fn after(stages: u8) -> D3D12_GLOBAL_BARRIER {
    after_scoped(stages, SHADERS, true)
}

#[cfg(windows)]
pub(crate) fn after_scoped(before: u8, after: u8, after_writes: bool) -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: sync_before_mask(before),
        SyncAfter: sync_after_mask(after),
        AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        AccessAfter: if after_writes {
            D3D12_BARRIER_ACCESS_UNORDERED_ACCESS
        } else {
            D3D12_BARRIER_ACCESS_SHADER_RESOURCE
        },
    }
}

/// Execution-only WAR barrier for `stages`: waits for prior reads in `stages`
/// to finish without flushing or invalidating L0/L1/L2 caches. On RX 7900 XT
/// (`indirect::floor::floor_sizing`) this runs in 0.173 us for compute (vs
/// 0.439 us RAW compute and 1.024 us with shared-WB RAM refill).
#[cfg(windows)]
pub(crate) fn after_war_scoped(before: u8, after: u8) -> D3D12_GLOBAL_BARRIER {
    D3D12_GLOBAL_BARRIER {
        SyncBefore: sync_before_mask(before),
        SyncAfter: sync_after_mask(after),
        AccessBefore: D3D12_BARRIER_ACCESS_NO_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS_NO_ACCESS,
    }
}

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
/// `[5]` emitted barriers with narrowed `SyncAfter` (not `ALL_SHADING`),
/// `[6]` RAW barriers emitted as `D3D12_BARRIER_TYPE_BUFFER` (no RB `l2_wb_pending`).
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
pub(crate) const OPT_BUF_RAW: usize = 6;

#[cfg(windows)]
pub(crate) fn count_opt(kind: usize) {
    OPT_COUNTS[kind].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(windows)]
pub(crate) fn opt_line(frames: f64, compute_joints: f64, skipped_joints: f64) {
    let c = OPT_COUNTS
        .each_ref()
        .map(|v| v.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    let total: f64 = c[..5].iter().sum();
    if total > 0.0 || compute_joints > 0.0 || skipped_joints > 0.0 {
        tracing::info!(
            "title barrier groups per frame: {total:.0} (WAR exec-only {:.0}, RAW narrowed {:.0}, skipped {:.0}, full RAW {:.0}, unnamed {:.0}, after-narrowed {:.0}, buf-only {:.0}); compute-only joints {:.1}, same-queue skipped {:.1}",
            c[OPT_WAR],
            c[OPT_NARROWED],
            c[OPT_SKIPPED],
            c[OPT_RAW],
            c[OPT_UNNAMED],
            c[OPT_NARROW_AFTER],
            c[OPT_BUF_RAW],
            compute_joints,
            skipped_joints,
        );
    }
}

#[cfg(windows)]
struct SyncResource(ID3D12Resource);
#[cfg(windows)]
// SAFETY: D3D12 resources are free-threaded and this sentinel is only borrowed
// read-only for `D3D12_BUFFER_BARRIER::pResource`.
unsafe impl Send for SyncResource {}
#[cfg(windows)]
unsafe impl Sync for SyncResource {}

/// One tiny host buffer used solely as `pResource` for buffer-scoped
/// `D3D12_BARRIER_TYPE_BUFFER` barriers (vkd3d emits `VkBufferMemoryBarrier2`,
/// which RADV treats as `is_buffer = true` so GL2 writeback defers to the
/// submit tail instead of flushing `WB_L2` on every `CmdBeginRendering` and
/// `EndCommandBuffer`).
#[cfg(windows)]
pub(crate) fn buffer_sentinel() -> Option<&'static ID3D12Resource> {
    static SENTINEL: std::sync::OnceLock<Option<SyncResource>> = std::sync::OnceLock::new();
    SENTINEL
        .get_or_init(|| {
            let host = crate::host::host()?;
            host.uav_buffer(64).map(SyncResource)
        })
        .as_ref()
        .map(|s| &s.0)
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

#[cfg(windows)]
pub(crate) unsafe fn record_buffer(
    list: &ID3D12GraphicsCommandList7,
    resource: &ID3D12Resource,
    barrier: &D3D12_GLOBAL_BARRIER,
) {
    #[cfg(feature = "diagnostics")]
    let _sample = crate::host::rtstamps::sample(|| list, "port: named buffer barrier");
    // SAFETY: `resource` outlives the synchronous `list.Barrier` call and the
    // `ManuallyDrop` handle is never dropped (zero refcount traffic).
    let buf = D3D12_BUFFER_BARRIER {
        SyncBefore: barrier.SyncBefore,
        SyncAfter: barrier.SyncAfter,
        AccessBefore: barrier.AccessBefore,
        AccessAfter: barrier.AccessAfter,
        pResource: std::mem::ManuallyDrop::new(Some(unsafe { std::ptr::read(resource) })),
        Offset: 0,
        Size: u64::MAX,
    };
    unsafe {
        list.Barrier(&[D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_BUFFER,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 {
                pBufferBarriers: &buf,
            },
        }]);
    }
}

#[cfg(windows)]
pub(crate) unsafe fn record_buffer_or_global(
    list: &ID3D12GraphicsCommandList7,
    barrier: &D3D12_GLOBAL_BARRIER,
) {
    if let Some(sentinel) = buffer_sentinel() {
        unsafe { record_buffer(list, sentinel, barrier) };
    } else {
        unsafe { record(list, barrier) };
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
        // Pure WAR (SRV -> UAV) sets war stages without write stages.
        let war = asked(&[[0x1000, 0x1000, 0x80, 0x10]]);
        assert!(war.named());
        assert_eq!(war.stages(), SHADERS);
        assert_eq!(war.war(), SHADERS);
        assert_eq!(war.writes(), 0);
        assert_eq!(Asked::from_word(war.word()), war);
        // Pure RAW (UAV -> SRV) sets write stages with zero WAR stages.
        let raw = asked(&[[0x1000, 0x1000, 0x10, 0x80]]);
        assert!(raw.named());
        assert_eq!(raw.stages(), SHADERS);
        assert_eq!(raw.war(), 0);
        assert_eq!(raw.writes(), SHADERS);
        assert_eq!(Asked::from_word(raw.word()), raw);
        // Mixed WAR + RAW preserves both war and write stages independently.
        let mixed = asked(&[[0x1000, 0x1000, 0x80, 0x10], [0x80, 0x80, 0x10, 0x80]]);
        assert_eq!(mixed.stages(), SHADERS);
        assert_eq!(mixed.war(), SHADERS);
        assert_eq!(mixed.writes(), COMPUTE);
        assert_eq!(Asked::from_word(mixed.word()), mixed);
        // NON_PIXEL_SHADING (0x2000) does not wait for pixel shading.
        let np = asked(&[[0x2000, 0x1000, 0x10, 0x80]]);
        assert_eq!(np.stages(), COMPUTE | DRAWS_NON_PIXEL);
        assert_eq!(np.war(), 0);
        assert_eq!(np.writes(), COMPUTE | DRAWS_NON_PIXEL);
        assert_eq!(Asked::from_word(np.word()), np);
        // RT AS build (0x800000) maps to COMPUTE; RAYTRACING (0x100) maps to COMPUTE | PIXEL.
        let rt_build = asked(&[[0x80_0000, 0x100, 0x8000, 0x4000]]);
        assert!(rt_build.named());
        assert_eq!(rt_build.writes(), COMPUTE);
        assert_eq!(rt_build.war(), 0);
        let rt_trace = asked(&[[0x100, 0x1000, 0x10, 0x80]]);
        assert!(rt_trace.named());
        assert_eq!(rt_trace.writes(), COMPUTE | DRAWS_PIXEL);
        // Release barrier (SyncAfter = NONE / AccessAfter = NO_ACCESS) still
        // waits for prior UAV writes with full `ALL_SHADING` scope so split
        // cross-list barriers stay sound.
        let release = asked(&[[0x1000, 0x0, 0x10, 0x8000_0000]]);
        assert!(release.named());
        assert_eq!(release.writes(), SHADERS);
        assert_eq!(release.war(), 0);
        assert_eq!(release.after_stages(), SHADERS);
        assert!(release.after_writes());
        // Pure compute->compute barrier narrows `after_stages` to `COMPUTE` and
        // preserves read-only `after_writes == false` on UAV -> SRV.
        let cs_to_cs = asked(&[[0x80, 0x80, 0x10, 0x80]]);
        assert!(cs_to_cs.named());
        assert_eq!(cs_to_cs.writes(), COMPUTE);
        assert_eq!(cs_to_cs.after_stages(), COMPUTE);
        assert!(!cs_to_cs.after_writes());
        assert_eq!(Asked::from_word(cs_to_cs.word()), cs_to_cs);
        // Compute->pixel barrier narrows `after_stages` to `DRAWS_PIXEL`.
        let cs_to_ps = asked(&[[0x80, 0x10, 0x10, 0x80]]);
        assert_eq!(cs_to_ps.after_stages(), DRAWS_PIXEL);
        assert!(!cs_to_ps.after_writes());
        // `EXECUTE_INDIRECT` (0x800) in `sync_after` keeps full `ALL_SHADING`.
        assert_eq!(finals.after_stages(), SHADERS);
        // COPY (0x200), CLEAR_UAV (0x8000), and ALL (0x1) stay UNNAMED (legacy UAV,
        // avoiding RADV TRANSFER_WRITE/COLOR_ATTACHMENT_WRITE CB/DB EOP flushes).
        assert!(!asked(&[[0x200, 0x1000, 0x400, 0x80]]).named());
        assert!(!asked(&[[0x8000, 0x80, 0x10, 0x10]]).named());
        assert!(!asked(&[[0x1, 0x1, 0x0, 0x0]]).named());
        // Buffer-only groups report `!has_non_buffer()`; GLOBAL/TEXTURE UAV groups report `has_non_buffer()`.
        assert!(!finals.has_non_buffer());
        assert!(!raw.has_non_buffer());
        assert!(Asked::ALL.has_non_buffer());
        let g_scope = [0x80u32, 0x80, 0x10, 0x80];
        let g_group = Group {
            kind: GLOBAL,
            count: 1,
            barriers: g_scope.as_ptr().cast(),
        };
        let g_asked = unsafe { Asked::of(1, (&raw const g_group).cast()) };
        assert!(g_asked.has_non_buffer());
        assert_eq!(Asked::from_word(g_asked.word()), g_asked);
        // TEXTURE barrier with null pResource stays conservatively `has_non_buffer()`.
        let mut t_bytes = [0u8; 64];
        for (w, word) in [0x80u32, 0x80, 0x10, 0x80].iter().enumerate() {
            t_bytes[w * 4..][..4].copy_from_slice(&word.to_le_bytes());
        }
        let t_group = Group {
            kind: TEXTURE,
            count: 1,
            barriers: t_bytes.as_ptr(),
        };
        let t_asked = unsafe { Asked::of(1, (&raw const t_group).cast()) };
        assert!(t_asked.has_non_buffer());
    }
}
