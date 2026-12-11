//! Target-independent assembly buffers (`hot` + `farcode` split, `LLP 0029` §2/§4) and
//! architecture-specific direct machine-code backends (`x86_64` and `aarch64`).

pub mod aarch64;
pub mod aarch64_enc;
pub mod x86_64;
pub mod x86_64_alloc;
pub mod x86_64_call;
pub mod x86_64_cold_stubs;
pub mod x86_64_dv;
pub mod x86_64_enc;
pub mod x86_64_exits;
pub mod x86_64_mem;
pub mod x86_64_stubs;
pub mod x86_64_vm_stubs;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum TargetArch {
    X86_64,
    Aarch64,
}

impl TargetArch {
    #[cfg(target_arch = "x86_64")]
    pub const HOST: Self = Self::X86_64;
    #[cfg(target_arch = "aarch64")]
    pub const HOST: Self = Self::Aarch64;
}

/// Completed position-independent machine code for one compiled JS function, split into
/// L1i-dense `hot` bytes followed by cold `farcode` (deopt stubs + slow-path calls) appended
/// contiguously at `farcode_offset`.
#[derive(Clone, Debug)]
pub struct CompiledCode {
    pub arch: TargetArch,
    pub fn_id: u32,
    /// Contiguous machine bytes (`[0..hot_len]` = hot loop code, `[hot_len..]` = farcode).
    pub bytes: Vec<u8>,
    pub hot_len: usize,
    pub num_root_slots: u16,
    pub deopt_stubs: usize,
}

impl CompiledCode {
    #[inline]
    pub fn farcode_len(&self) -> usize {
        self.bytes.len().saturating_sub(self.hot_len)
    }
}

/// Label ID inside a `CodeBuf` (resolved after concatenating `hot` and `farcode`).
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Label(pub u32);

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Section {
    Hot,
    Far,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum FixupKind {
    /// x86_64 `rel32` at `patch_off`, relative to `patch_off + 4`.
    X86Rel32,
    /// aarch64 `B` / `BL` `imm26` at `patch_off` (4-byte instruction word).
    Arm64Branch26,
    /// aarch64 `B.cond` / `CBZ` / `CBNZ` `imm19` at `patch_off` (bits `23:5`).
    Arm64Cond19,
}

#[derive(Copy, Clone, Debug)]
pub struct Fixup {
    pub section: Section,
    pub patch_off: usize,
    pub target: Label,
    pub kind: FixupKind,
}

/// Dual-stream (`hot` + `farcode`) assembler buffer with forward/backward label patching.
pub struct CodeBuf {
    pub hot: Vec<u8>,
    pub far: Vec<u8>,
    pub active: Section,
    labels: Vec<Option<(Section, usize)>>,
    fixups: Vec<Fixup>,
}

impl Default for CodeBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl CodeBuf {
    pub fn new() -> Self {
        Self {
            hot: Vec::with_capacity(512),
            far: Vec::with_capacity(256),
            active: Section::Hot,
            labels: Vec::with_capacity(32),
            fixups: Vec::with_capacity(32),
        }
    }

    pub fn new_label(&mut self) -> Label {
        let id = Label(self.labels.len() as u32);
        self.labels.push(None);
        id
    }

    pub fn bind(&mut self, lbl: Label) {
        let off = self.cur_buf().len();
        debug_assert!(self.labels[lbl.0 as usize].is_none(), "label bound twice");
        self.labels[lbl.0 as usize] = Some((self.active, off));
    }

    #[inline]
    pub fn set_section(&mut self, s: Section) {
        self.active = s;
    }

    #[inline]
    pub fn cur_buf(&self) -> &[u8] {
        match self.active {
            Section::Hot => &self.hot,
            Section::Far => &self.far,
        }
    }

    #[inline]
    pub fn cur_buf_mut(&mut self) -> &mut Vec<u8> {
        match self.active {
            Section::Hot => &mut self.hot,
            Section::Far => &mut self.far,
        }
    }

    #[inline]
    pub fn emit_u8(&mut self, b: u8) {
        self.cur_buf_mut().push(b);
    }

    #[inline]
    pub fn emit_bytes(&mut self, bs: &[u8]) {
        self.cur_buf_mut().extend_from_slice(bs);
    }

    #[inline]
    pub fn emit_u32(&mut self, v: u32) {
        self.cur_buf_mut().extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub fn emit_i32(&mut self, v: i32) {
        self.cur_buf_mut().extend_from_slice(&v.to_le_bytes());
    }

    #[inline]
    pub fn emit_u64(&mut self, v: u64) {
        self.cur_buf_mut().extend_from_slice(&v.to_le_bytes());
    }

    pub fn record_fixup(&mut self, patch_off: usize, target: Label, kind: FixupKind) {
        self.fixups.push(Fixup {
            section: self.active,
            patch_off,
            target,
            kind,
        });
    }

    /// Concatenate `hot` (padded to 16-byte alignment) + `far` and patch every branch fixup.
    /// Returns `(merged_bytes, hot_len)` or an error if any label is unbound or out of branch range.
    pub fn finish(self) -> Result<(Vec<u8>, usize), String> {
        let (out, hot_len, _) = self.finish_inner(&[])?;
        Ok((out, hot_len))
    }

    /// Same as `finish()`, also returning the final byte offsets of the requested `exported` labels.
    pub fn finish_with_labels(self, exported: &[Label]) -> Result<(Vec<u8>, Vec<usize>), String> {
        let (out, _, offs) = self.finish_inner(exported)?;
        Ok((out, offs))
    }

    fn finish_inner(mut self, exported: &[Label]) -> Result<(Vec<u8>, usize, Vec<usize>), String> {
        // Pad hot section to 16-byte alignment with NOP / 0x00.
        while (self.hot.len() & 15) != 0 {
            self.hot.push(0x90);
        }
        let hot_len = self.hot.len();
        let mut out = self.hot;
        out.extend_from_slice(&self.far);

        let resolve_pos = |sec: Section, off: usize| -> usize {
            match sec {
                Section::Hot => off,
                Section::Far => hot_len + off,
            }
        };

        for fx in &self.fixups {
            let Some((t_sec, t_off)) = self.labels[fx.target.0 as usize] else {
                return Err(format!("unbound label {:?}", fx.target));
            };
            let src = resolve_pos(fx.section, fx.patch_off);
            let dst = resolve_pos(t_sec, t_off);
            match fx.kind {
                FixupKind::X86Rel32 => {
                    let disp = (dst as i64) - ((src + 4) as i64);
                    let d32 = i32::try_from(disp)
                        .map_err(|_| format!("x86_64 rel32 overflow: {disp}"))?;
                    out[src..src + 4].copy_from_slice(&d32.to_le_bytes());
                }
                FixupKind::Arm64Branch26 => {
                    let delta = (dst as i64) - (src as i64);
                    if (delta & 3) != 0 || !(-0x0800_0000..0x0800_0000).contains(&delta) {
                        return Err(format!("aarch64 B26 range error: {delta}"));
                    }
                    let imm26 = ((delta >> 2) as u32) & 0x03FF_FFFF;
                    let word = u32::from_le_bytes(out[src..src + 4].try_into().unwrap());
                    let patched = (word & 0xFC00_0000) | imm26;
                    out[src..src + 4].copy_from_slice(&patched.to_le_bytes());
                }
                FixupKind::Arm64Cond19 => {
                    let delta = (dst as i64) - (src as i64);
                    if (delta & 3) != 0 || !(-0x0010_0000..0x0010_0000).contains(&delta) {
                        return Err(format!("aarch64 B19 range error: {delta}"));
                    }
                    let imm19 = ((delta >> 2) as u32) & 0x0007_FFFF;
                    let word = u32::from_le_bytes(out[src..src + 4].try_into().unwrap());
                    let patched = (word & 0xFF00_001F) | (imm19 << 5);
                    out[src..src + 4].copy_from_slice(&patched.to_le_bytes());
                }
            }
        }
        let mut offs = Vec::with_capacity(exported.len());
        for &l in exported {
            let Some((sec, off)) = self.labels[l.0 as usize] else {
                return Err(format!("unbound exported label {:?}", l));
            };
            offs.push(resolve_pos(sec, off));
        }
        Ok((out, hot_len, offs))
    }
}
