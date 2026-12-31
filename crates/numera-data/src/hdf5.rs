//! HDF5 files, read and written by hand (no HDF5 library), for MATLAB v7.3 MAT files and
//! plain `.h5` files in `load` and `save`.
//!
//! Read: superblocks v0–v3; object headers v1 and v2; groups stored as symbol tables
//! (B-tree v1 + local heap) or as compact link messages; datasets that are compact,
//! contiguous or chunked (B-tree v1 index, or the v4 single-chunk and implicit indexes),
//! with the deflate, shuffle and Fletcher-32 filters; integer, float, fixed and
//! variable-length string, compound (complex) and object-reference types. Dense groups
//! (fractal heaps), the newer chunk indexes and other filters give a friendly error.
//!
//! MATLAB v7.3 conventions: arrays are stored transposed (HDF5 dims are MATLAB's reversed),
//! the `MATLAB_class` attribute names the class, text is UTF-16 `char`, logicals are uint8,
//! empty arrays hold their size with `MATLAB_empty`, cells are object references into
//! `/#refs#`, structs are groups, and complex numbers a compound of `real` and `imag`.
//! Files without `MATLAB_class` (from h5py, for example) are read by their datatype, with
//! dims reversed like MATLAB's `h5read`, and groups become structs.
//!
//! Write: superblock v0, v1 object headers, symbol-table groups and contiguous datasets,
//! laid out like MATLAB's own v7.3 files, after the 512-byte MAT header for `.mat`.

use flate2::read::ZlibDecoder;
use numera_core::containers::{CellArray, StructArray};
use numera_core::data::{Column, Table};
use numera_core::error::{Error, Result};
use numera_core::time::{TimeKind, DAY};
use numera_core::numtype::{self, NumClass};
use numera_core::value::Value;
use numera_core::Matrix;
use std::io::Read;
use std::rc::Rc;

const UNDEF: u64 = u64::MAX;
const SIGNATURE: &[u8; 8] = b"\x89HDF\r\n\x1a\n";

fn bad(what: impl std::fmt::Display) -> Error {
    Error::msg(format!("not a readable HDF5 file: {what}"))
}

/// A little-endian reader over a byte slice.
struct R<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> R<'a> {
    fn new(b: &'a [u8], p: usize) -> R<'a> {
        R { b, p }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.b.get(self.p..self.p.checked_add(n).ok_or_else(|| bad("a size overflows"))?).ok_or_else(|| bad("it ends early"))?;
        self.p += n;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
    fn uint(&mut self, n: usize) -> Result<u64> {
        Ok(le(self.take(n)?))
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(self.uint(2)? as u16)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(self.uint(4)? as u32)
    }
}

fn le(b: &[u8]) -> u64 {
    b.iter().rev().fold(0u64, |acc, &x| (acc << 8) | x as u64)
}

/// The product of sizes read from a file, saturating instead of overflowing.
fn prod(d: &[u64]) -> u64 {
    d.iter().fold(1u64, |a, &b| a.saturating_mul(b))
}

/// Objects a file may make the reader visit in all (each group, dataset and cell element
/// counts once; objects shared by several groups are read once, see `Reader::memo`).
const VISIT_BUDGET: usize = 1_000_000;

fn pad8(n: usize) -> usize {
    n.div_ceil(8) * 8
}

// ---------------------------------------------------------------- datatypes

#[derive(Clone, Debug, PartialEq)]
enum Dtype {
    Int { size: usize, signed: bool, be: bool },
    Float { size: usize, be: bool },
    Str { size: usize },
    VlenStr,
    /// A variable-length sequence of this base type (MATLAB_fields).
    VlenSeq(Box<Dtype>),
    Ref,
    Compound { size: usize, members: Vec<(String, usize, Dtype)> },
    Other { class: u8, size: usize },
}

impl Dtype {
    fn size(&self) -> usize {
        match self {
            Dtype::Int { size, .. } | Dtype::Float { size, .. } | Dtype::Str { size } | Dtype::Compound { size, .. } | Dtype::Other { size, .. } => *size,
            Dtype::VlenStr | Dtype::VlenSeq(_) => 16,
            Dtype::Ref => 8,
        }
    }

    /// The real and imaginary member of a complex compound.
    fn complex(&self) -> Option<(&Dtype, usize, usize)> {
        let Dtype::Compound { members, .. } = self else { return None };
        if members.len() != 2 {
            return None;
        }
        let re = members.iter().find(|m| matches!(m.0.to_lowercase().as_str(), "real" | "r" | "re"))?;
        let im = members.iter().find(|m| matches!(m.0.to_lowercase().as_str(), "imag" | "i" | "im"))?;
        (re.2 == im.2 && matches!(re.2, Dtype::Float { .. } | Dtype::Int { .. })).then_some((&re.2, re.1, im.1))
    }
}

/// A datatype message: the type and the bytes it took.
fn dtype(b: &[u8]) -> Result<(Dtype, usize)> {
    let mut r = R::new(b, 0);
    let cv = r.u8()?;
    let (class, version) = (cv & 0x0f, cv >> 4);
    let bits = r.take(3)?;
    let size = r.u32()? as usize;
    Ok(match class {
        0 if matches!(size, 1 | 2 | 4 | 8) => {
            r.skip(4)?;
            (Dtype::Int { size, signed: bits[0] & 0x08 != 0, be: bits[0] & 1 != 0 }, 12)
        }
        0 => (Dtype::Other { class, size }, 12),
        1 => {
            r.skip(12)?;
            (Dtype::Float { size, be: bits[0] & 1 != 0 }, 20)
        }
        3 => (Dtype::Str { size }, 8),
        7 => (if bits[0] & 0x0f == 0 { Dtype::Ref } else { Dtype::Other { class, size } }, 8),
        9 => {
            let (base, used) = dtype(b.get(8..).ok_or_else(|| bad("a datatype is short"))?)?;
            (if bits[0] & 0x0f == 1 { Dtype::VlenStr } else { Dtype::VlenSeq(Box::new(base)) }, 8 + used)
        }
        6 => {
            let n = bits[0] as usize | (bits[1] as usize) << 8;
            let mut members = Vec::with_capacity(n);
            for _ in 0..n {
                let start = r.p;
                let end = b.get(start..).and_then(|t| t.iter().position(|&c| c == 0)).ok_or_else(|| bad("a compound member has no name"))? + start;
                let name = String::from_utf8_lossy(&b[start..end]).into_owned();
                r.p = if version < 3 { start + pad8(end - start + 1) } else { end + 1 };
                let offset = if version < 3 {
                    r.u32()? as usize
                } else {
                    let w = match size {
                        0..=0xff => 1,
                        0x100..=0xffff => 2,
                        0x1_0000..=0xff_ffff => 3,
                        _ => 4,
                    };
                    r.uint(w)? as usize
                };
                if version == 1 {
                    r.skip(28)?;
                }
                let (t, used) = dtype(b.get(r.p..).ok_or_else(|| bad("a datatype is short"))?)?;
                r.p += used;
                members.push((name, offset, t));
            }
            (Dtype::Compound { size, members }, r.p)
        }
        // time, bitfield, opaque, enum, array: not read; the size is right for skipping
        _ => (Dtype::Other { class, size }, 8),
    })
}

/// Numbers of one integer or float type.
fn numbers(t: &Dtype, d: &[u8], stride: usize, offset: usize, n: usize) -> Result<Vec<f64>> {
    let get = |k: usize, size: usize| -> Result<&[u8]> { d.get(k * stride + offset..k * stride + offset + size).ok_or_else(|| bad("a dataset is shorter than its size")) };
    let mut out = Vec::with_capacity(n);
    match *t {
        Dtype::Int { size, signed, be } => {
            for k in 0..n {
                let mut b = get(k, size)?.to_vec();
                if be {
                    b.reverse();
                }
                let u = le(&b);
                out.push(if signed && size < 8 {
                    let shift = 64 - 8 * size as u32;
                    (((u << shift) as i64) >> shift) as f64
                } else if signed {
                    u as i64 as f64
                } else {
                    u as f64
                });
            }
        }
        Dtype::Float { size, be } => {
            for k in 0..n {
                let mut b = get(k, size)?.to_vec();
                if be {
                    b.reverse();
                }
                out.push(match size {
                    4 => f32::from_le_bytes(b.try_into().expect("4 bytes")) as f64,
                    8 => f64::from_le_bytes(b.try_into().expect("8 bytes")),
                    _ => return Err(bad(format!("a {size}-byte float"))),
                });
            }
        }
        _ => return Err(bad("numbers of a non-numeric type")),
    }
    Ok(out)
}

// ---------------------------------------------------------------- the file

/// An open HDF5 file: its bytes, the base address and the sizes of offsets and lengths.
struct H5<'a> {
    d: &'a [u8],
    base: u64,
    so: usize,
    sl: usize,
}

/// One header message.
struct Msg<'a> {
    ty: u16,
    data: &'a [u8],
}

struct Attr<'a> {
    name: String,
    t: Dtype,
    dims: Vec<u64>,
    data: &'a [u8],
}

enum Layout<'a> {
    Compact(&'a [u8]),
    Contiguous(u64, u64),
    /// B-tree v1 address and chunk dims (without the element size).
    Chunked(u64, Vec<u64>),
    /// One chunk: address, stored size, filter mask, chunk dims.
    Single(u64, u64, u32, Vec<u64>),
    /// Chunks one after another, unfiltered: address, chunk dims.
    Implicit(u64, Vec<u64>),
}

enum Read_ {
    Val(Value),
    Skip(String),
}

impl<'a> H5<'a> {
    fn open(d: &'a [u8]) -> Result<(H5<'a>, u64)> {
        let mut pos = 0usize;
        while d.get(pos..pos + 8) != Some(SIGNATURE) {
            pos = if pos == 0 { 512 } else { pos * 2 };
            if pos + 8 > d.len() {
                return Err(bad("no HDF5 signature"));
            }
        }
        let mut r = R::new(d, pos + 8);
        let version = r.u8()?;
        match version {
            0 | 1 => {
                r.skip(4)?;
                let so = r.u8()? as usize;
                let sl = r.u8()? as usize;
                r.skip(1 + 2 + 2 + 4)?;
                if version == 1 {
                    r.skip(4)?;
                }
                let mut f = H5 { d, base: 0, so, sl };
                f.check_sizes()?;
                f.base = r.uint(so)?;
                r.skip(3 * so)?;
                // root symbol table entry: name offset, object header address
                r.skip(so)?;
                let root = r.uint(so)?;
                Ok((f, root))
            }
            2 | 3 => {
                let so = r.u8()? as usize;
                let sl = r.u8()? as usize;
                r.skip(1)?;
                let mut f = H5 { d, base: 0, so, sl };
                f.check_sizes()?;
                f.base = r.uint(so)?;
                r.skip(2 * so)?;
                let root = r.uint(so)?;
                Ok((f, root))
            }
            v => Err(bad(format!("superblock version {v}"))),
        }
    }

    fn check_sizes(&self) -> Result<()> {
        if ![2, 4, 8].contains(&self.so) || ![2, 4, 8].contains(&self.sl) {
            return Err(bad("unusual address sizes"));
        }
        Ok(())
    }

    fn undef(&self, a: u64) -> bool {
        a == UNDEF || (self.so < 8 && a == (1u64 << (8 * self.so)) - 1)
    }

    fn at(&self, addr: u64) -> Result<usize> {
        let p = self.base.checked_add(addr).ok_or_else(|| bad("an address overflows"))? as usize;
        if p > self.d.len() {
            return Err(bad("an address points past the end"));
        }
        Ok(p)
    }

    fn reader(&self, addr: u64) -> Result<R<'a>> {
        Ok(R::new(self.d, self.at(addr)?))
    }

    fn bytes(&self, addr: u64, len: u64) -> Result<&'a [u8]> {
        let p = self.at(addr)?;
        self.d.get(p..p + len as usize).ok_or_else(|| bad("data runs past the end"))
    }

    /// The messages of an object header, continuations followed.
    fn header(&self, addr: u64) -> Result<Vec<Msg<'a>>> {
        let mut r = self.reader(addr)?;
        let mut msgs = Vec::new();
        if r.b.get(r.p..r.p + 4) == Some(b"OHDR") {
            r.skip(4)?;
            if r.u8()? != 2 {
                return Err(bad("object header version"));
            }
            let flags = r.u8()?;
            if flags & 0x20 != 0 {
                r.skip(16)?;
            }
            if flags & 0x10 != 0 {
                r.skip(4)?;
            }
            let size = r.uint(1 << (flags & 3))? as usize;
            let mut blocks = vec![(r.p, r.p + size)];
            let mut k = 0;
            while k < blocks.len() {
                let (start, end) = blocks[k];
                k += 1;
                let mut m = R::new(self.d, start);
                let hdr = if flags & 0x04 != 0 { 6 } else { 4 };
                while m.p + hdr <= end {
                    let ty = m.u8()? as u16;
                    let len = m.u16()? as usize;
                    let mflags = m.u8()?;
                    if flags & 0x04 != 0 {
                        m.skip(2)?;
                    }
                    let data = m.take(len)?;
                    self.push_msg(&mut msgs, &mut blocks, ty, mflags, data, true)?;
                }
            }
        } else {
            if r.u8()? != 1 {
                return Err(bad("object header version"));
            }
            r.skip(1)?;
            let _n = r.u16()?;
            r.skip(4)?;
            let size = r.u32()? as usize;
            r.skip(4)?;
            let mut blocks = vec![(r.p, r.p + size)];
            let mut k = 0;
            while k < blocks.len() {
                let (start, end) = blocks[k];
                k += 1;
                let mut m = R::new(self.d, start);
                while m.p + 8 <= end {
                    let ty = m.u16()?;
                    let len = m.u16()? as usize;
                    let mflags = m.u8()?;
                    m.skip(3)?;
                    let data = m.take(len)?;
                    self.push_msg(&mut msgs, &mut blocks, ty, mflags, data, false)?;
                }
            }
        }
        Ok(msgs)
    }

    fn push_msg(&self, msgs: &mut Vec<Msg<'a>>, blocks: &mut Vec<(usize, usize)>, ty: u16, mflags: u8, data: &'a [u8], v2: bool) -> Result<()> {
        if ty == 0x10 {
            let mut c = R::new(data, 0);
            let (off, len) = (c.uint(self.so)?, c.uint(self.sl)? as usize);
            let p = self.at(off)?;
            if blocks.len() > 10_000 {
                return Err(bad("too many header continuations"));
            }
            // v2 continuation blocks start with OCHK and end with a checksum
            blocks.push(if v2 { (p + 4, p + len - 4) } else { (p, p + len) });
        } else if ty != 0 {
            if mflags & 0x02 != 0 && matches!(ty, 0x01 | 0x03) {
                return Err(bad("shared (committed) datatypes are not supported"));
            }
            msgs.push(Msg { ty, data });
        }
        Ok(())
    }

    fn attrs(&self, msgs: &[Msg<'a>]) -> Result<Vec<Attr<'a>>> {
        let mut out = Vec::new();
        for m in msgs.iter().filter(|m| m.ty == 0x0C) {
            let mut r = R::new(m.data, 0);
            let version = r.u8()?;
            r.skip(1)?;
            let (ns, ts, ss) = (r.u16()? as usize, r.u16()? as usize, r.u16()? as usize);
            if version >= 3 {
                r.skip(1)?;
            }
            let pad = |n: usize| if version == 1 { pad8(n) } else { n };
            let name = r.take(pad(ns))?;
            let name = String::from_utf8_lossy(&name[..ns.saturating_sub(1).min(name.len())]).trim_end_matches('\0').to_string();
            let tb = r.take(pad(ts))?;
            let sb = r.take(pad(ss))?;
            let Ok((t, _)) = dtype(tb) else { continue };
            let (dims, _) = dataspace(sb)?;
            out.push(Attr { name, t, dims, data: &m.data[r.p..] });
        }
        Ok(out)
    }

    /// Text of a string attribute or one string element (fixed or variable length).
    fn text(&self, t: &Dtype, d: &[u8]) -> Result<String> {
        match t {
            Dtype::Str { size } => Ok(String::from_utf8_lossy(&d[..(*size).min(d.len())]).trim_end_matches(['\0', ' ']).to_string()),
            Dtype::VlenStr | Dtype::VlenSeq(_) => {
                let mut r = R::new(d, 0);
                let len = r.u32()? as usize;
                let coll = r.uint(self.so)?;
                let idx = r.u32()?;
                if len == 0 || self.undef(coll) || coll == 0 {
                    return Ok(String::new());
                }
                let obj = self.global_heap(coll, idx)?;
                Ok(String::from_utf8_lossy(&obj[..len.min(obj.len())]).into_owned())
            }
            _ => Err(bad("text of a non-string type")),
        }
    }

    fn global_heap(&self, addr: u64, idx: u32) -> Result<&'a [u8]> {
        let mut r = self.reader(addr)?;
        if r.take(4)? != b"GCOL" {
            return Err(bad("a global heap has no signature"));
        }
        r.skip(4)?;
        let size = r.uint(self.sl)? as usize;
        let end = self.at(addr)? + size;
        while r.p + 8 + self.sl <= end {
            let i = r.u16()?;
            r.skip(6)?;
            let n = r.uint(self.sl)? as usize;
            if i == 0 {
                break;
            }
            let data = r.take(n)?;
            r.skip(pad8(n) - n)?;
            if u32::from(i) == idx {
                return Ok(data);
            }
        }
        Err(bad("a string is missing from the global heap"))
    }

    /// The members of a group, in name order for symbol tables and link order otherwise.
    fn members(&self, msgs: &[Msg<'a>]) -> Result<Vec<(String, u64)>> {
        let mut out = Vec::new();
        if let Some(m) = msgs.iter().find(|m| m.ty == 0x11) {
            let mut r = R::new(m.data, 0);
            let (tree, heap) = (r.uint(self.so)?, r.uint(self.so)?);
            let mut h = self.reader(heap)?;
            if h.take(4)? != b"HEAP" {
                return Err(bad("a local heap has no signature"));
            }
            h.skip(4)?;
            let _seg = h.uint(self.sl)?;
            h.skip(self.sl)?;
            let data = self.at(h.uint(self.so)?)?;
            let mut snods = Vec::new();
            self.btree(tree, 0, &mut |_, child| {
                snods.push(child);
                Ok(())
            })?;
            for s in snods {
                let mut r = self.reader(s)?;
                if r.take(4)? != b"SNOD" {
                    return Err(bad("a symbol node has no signature"));
                }
                r.skip(2)?;
                let n = r.u16()?;
                for _ in 0..n {
                    let name_off = r.uint(self.so)? as usize;
                    let addr = r.uint(self.so)?;
                    r.skip(24)?;
                    let name = data.checked_add(name_off).and_then(|start| self.d.get(start..)).ok_or_else(|| bad("a member name lies outside the file"))?;
                    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                    out.push((String::from_utf8_lossy(&name[..end]).into_owned(), addr));
                }
            }
            return Ok(out);
        }
        if let Some(info) = msgs.iter().find(|m| m.ty == 0x02) {
            let mut r = R::new(info.data, 0);
            r.skip(1)?;
            let flags = r.u8()?;
            if flags & 1 != 0 {
                r.skip(8)?;
            }
            let heap = r.uint(self.so)?;
            if !self.undef(heap) {
                return Err(Error::msg("this HDF5 file has a group with many members (dense storage), which Numera cannot read yet")
                    .hint("in h5py, open the file with libver=\"earliest\" when writing; MATLAB's own v7.3 files work"));
            }
        }
        for m in msgs.iter().filter(|m| m.ty == 0x06) {
            let mut r = R::new(m.data, 0);
            r.skip(1)?;
            let flags = r.u8()?;
            let ltype = if flags & 0x08 != 0 { r.u8()? } else { 0 };
            if flags & 0x04 != 0 {
                r.skip(8)?;
            }
            if flags & 0x10 != 0 {
                r.skip(1)?;
            }
            let n = r.uint(1 << (flags & 3))? as usize;
            let name = String::from_utf8_lossy(r.take(n)?).into_owned();
            if ltype == 0 {
                out.push((name, r.uint(self.so)?));
            }
        }
        Ok(out)
    }

    /// Walk a version 1 B-tree: `leaf(key, child)` for each child of a level-0 node, where
    /// the key is the bytes before the child.
    fn btree(&self, addr: u64, depth: usize, leaf: &mut dyn FnMut(&'a [u8], u64) -> Result<()>) -> Result<()> {
        if depth > 64 {
            return Err(bad("a B-tree is too deep"));
        }
        let mut r = self.reader(addr)?;
        if r.take(4)? != b"TREE" {
            return Err(bad("a B-tree node has no signature"));
        }
        let ty = r.u8()?;
        let level = r.u8()?;
        let n = r.u16()? as usize;
        r.skip(2 * self.so)?;
        let key_len = if ty == 0 { self.sl } else { 0 };
        let key_len = if ty == 1 {
            // chunk keys: size, mask, then one offset per dimension; the dimensions are
            // found from the distance between children
            return self.chunk_btree(addr, level, n, depth, leaf);
        } else {
            key_len
        };
        for _ in 0..n {
            let key = r.take(key_len)?;
            let child = r.uint(self.so)?;
            if level == 0 {
                leaf(key, child)?;
            } else {
                self.btree(child, depth + 1, leaf)?;
            }
        }
        Ok(())
    }

    fn chunk_btree(&self, addr: u64, level: u8, n: usize, depth: usize, leaf: &mut dyn FnMut(&'a [u8], u64) -> Result<()>) -> Result<()> {
        let rank = CHUNK_RANK.with(|c| c.get());
        let key_len = 8 + 8 * rank;
        let mut r = self.reader(addr)?;
        r.skip(8 + 2 * self.so)?;
        for _ in 0..n {
            let key = r.take(key_len)?;
            let child = r.uint(self.so)?;
            if level == 0 {
                leaf(key, child)?;
            } else {
                self.btree(child, depth + 1, leaf)?;
            }
        }
        Ok(())
    }

    fn layout(&self, msgs: &[Msg<'a>]) -> Result<Option<Layout<'a>>> {
        let Some(m) = msgs.iter().find(|m| m.ty == 0x08) else { return Ok(None) };
        let mut r = R::new(m.data, 0);
        let version = r.u8()?;
        Ok(Some(match version {
            1 | 2 => {
                let rank = r.u8()? as usize;
                let class = r.u8()?;
                r.skip(5)?;
                let addr = if class != 0 { r.uint(self.so)? } else { 0 };
                let dims: Vec<u64> = (0..rank).map(|_| r.u32().map(u64::from)).collect::<Result<_>>()?;
                match class {
                    0 => {
                        r.skip(4)?;
                        let size = r.u32()? as usize;
                        Layout::Compact(r.take(size)?)
                    }
                    1 => Layout::Contiguous(addr, prod(&dims)),
                    _ => Layout::Chunked(addr, dims[..rank.saturating_sub(1)].to_vec()),
                }
            }
            3 => match r.u8()? {
                0 => {
                    let size = r.u16()? as usize;
                    Layout::Compact(r.take(size)?)
                }
                1 => Layout::Contiguous(r.uint(self.so)?, r.uint(self.sl)?),
                _ => {
                    let rank = r.u8()? as usize;
                    let addr = r.uint(self.so)?;
                    let dims: Vec<u64> = (0..rank).map(|_| r.u32().map(u64::from)).collect::<Result<_>>()?;
                    Layout::Chunked(addr, dims[..rank.saturating_sub(1)].to_vec())
                }
            },
            4 => match r.u8()? {
                0 => {
                    let size = r.u16()? as usize;
                    Layout::Compact(r.take(size)?)
                }
                1 => Layout::Contiguous(r.uint(self.so)?, r.uint(self.sl)?),
                2 => {
                    let flags = r.u8()?;
                    let rank = r.u8()? as usize;
                    let w = r.u8()? as usize;
                    let dims: Vec<u64> = (0..rank).map(|_| r.uint(w)).collect::<Result<_>>()?;
                    let dims = dims[..rank.saturating_sub(1)].to_vec();
                    match r.u8()? {
                        1 => {
                            let (size, mask) = if flags & 2 != 0 { (r.uint(self.sl)?, r.u32()?) } else { (u64::MAX, 0) };
                            Layout::Single(r.uint(self.so)?, size, mask, dims)
                        }
                        2 => Layout::Implicit(r.uint(self.so)?, dims),
                        k => {
                            return Err(Error::msg(format!("this HDF5 dataset uses a chunk index (type {k}) that Numera cannot read yet"))
                                .hint("write the file with the earliest file format (h5py: libver=\"earliest\"), or without chunking"))
                        }
                    }
                }
                c => return Err(bad(format!("data layout class {c}"))),
            },
            v => return Err(bad(format!("data layout version {v}"))),
        }))
    }

    fn filters(&self, msgs: &[Msg<'a>]) -> Result<Vec<(u16, Vec<u32>)>> {
        let Some(m) = msgs.iter().find(|m| m.ty == 0x0B) else { return Ok(vec![]) };
        let mut r = R::new(m.data, 0);
        let version = r.u8()?;
        let n = r.u8()?;
        if version == 1 {
            r.skip(6)?;
        }
        let mut out = Vec::new();
        for _ in 0..n {
            let id = r.u16()?;
            let name_len = if version == 1 || id >= 256 { r.u16()? as usize } else { 0 };
            r.skip(2)?;
            let nv = r.u16()? as usize;
            r.skip(if version == 1 { pad8(name_len) } else { name_len })?;
            let vals = (0..nv).map(|_| r.u32()).collect::<Result<Vec<_>>>()?;
            if version == 1 && nv % 2 == 1 {
                r.skip(4)?;
            }
            out.push((id, vals));
        }
        Ok(out)
    }

    /// Undo a chunk's filters (those not masked off), last first.
    /// `max` is the size of the chunk once decompressed: a compressed chunk that inflates to
    /// more is damaged (or made to fill memory) and is refused.
    fn unfilter(&self, mut data: Vec<u8>, filters: &[(u16, Vec<u32>)], mask: u32, elem: usize, max: u64) -> Result<Vec<u8>> {
        for (k, (id, vals)) in filters.iter().enumerate().rev() {
            if mask & (1 << k) != 0 {
                continue;
            }
            data = match id {
                1 => {
                    let mut out = Vec::new();
                    ZlibDecoder::new(&data[..]).take(max.saturating_add(1)).read_to_end(&mut out).map_err(|e| bad(format!("a compressed chunk is damaged ({e})")))?;
                    if out.len() as u64 > max {
                        return Err(bad("a compressed chunk is larger than its chunk"));
                    }
                    out
                }
                2 => {
                    let size = vals.first().map_or(elem, |&s| s as usize).max(1);
                    let n = data.len() / size;
                    let mut out = data.clone();
                    for i in 0..n {
                        for b in 0..size {
                            out[i * size + b] = data[b * n + i];
                        }
                    }
                    out
                }
                3 => {
                    data.truncate(data.len().saturating_sub(4));
                    data
                }
                other => {
                    let name = match other {
                        4 => "szip",
                        5 => "nbit",
                        6 => "scale-offset",
                        32001 => "blosc",
                        32004 => "lz4",
                        32015 => "zstd",
                        _ => "an unknown",
                    };
                    return Err(Error::msg(format!("this HDF5 dataset uses the {name} filter ({other}), which Numera cannot read")).hint("save it with gzip (deflate) compression or none"));
                }
            };
        }
        Ok(data)
    }

    /// The raw bytes of a dataset, in HDF5 (C) order: dims, type and bytes.
    fn dataset(&self, msgs: &[Msg<'a>]) -> Result<(Vec<u64>, Dtype, Vec<u8>)> {
        let ds = msgs.iter().find(|m| m.ty == 0x01).ok_or_else(|| bad("a dataset has no dataspace"))?;
        let (dims, null) = dataspace(ds.data)?;
        let tm = msgs.iter().find(|m| m.ty == 0x03).ok_or_else(|| bad("a dataset has no datatype"))?;
        let (t, _) = dtype(tm.data)?;
        let es = t.size();
        let n: u64 = if null { 0 } else { prod(&dims) };
        // a dataset cannot hold more than the file does, even compressed (zlib packs at most
        // about 1032 to 1), nor more than memory allows
        let cap = (self.d.len() as u64).saturating_mul(1100).clamp(1 << 16, 1 << 32);
        let total = n.checked_mul(es as u64).filter(|&t| t <= cap).ok_or_else(|| bad("a dataset is larger than the file can hold"))? as usize;
        numera_core::alloc::numel_of(&[total], 1)?;
        let layout = self.layout(msgs)?.ok_or_else(|| bad("a dataset has no layout"))?;
        let filters = self.filters(msgs)?;
        let raw = match layout {
            Layout::Compact(b) => b.to_vec(),
            Layout::Contiguous(addr, size) => {
                if self.undef(addr) || total == 0 {
                    vec![0; total]
                } else {
                    self.bytes(addr, size.min(total as u64))?.to_vec()
                }
            }
            Layout::Chunked(tree, cdims) => {
                let mut out = vec![0u8; total];
                if self.undef(tree) || total == 0 {
                    return Ok((dims, t, out));
                }
                let rank = cdims.len();
                CHUNK_RANK.with(|c| c.set(rank + 1));
                let mut chunks = Vec::new();
                self.btree(tree, 0, &mut |key, child| {
                    let mut k = R::new(key, 0);
                    let size = k.u32()? as u64;
                    let mask = k.u32()?;
                    let off: Vec<u64> = (0..rank).map(|_| k.uint(8)).collect::<Result<_>>()?;
                    chunks.push((off, size, mask, child));
                    Ok(())
                })?;
                let csize = prod(&cdims).saturating_mul(es as u64);
                for (off, size, mask, addr) in chunks {
                    let data = self.unfilter(self.bytes(addr, size)?.to_vec(), &filters, mask, es, csize)?;
                    place(&mut out, &data, &dims, &cdims, &off, es);
                }
                out
            }
            Layout::Single(addr, size, mask, cdims) => {
                let csize = prod(&cdims).saturating_mul(es as u64);
                let size = if size == u64::MAX { csize } else { size };
                let data = self.unfilter(self.bytes(addr, size)?.to_vec(), &filters, mask, es, csize)?;
                let mut out = vec![0u8; total];
                place(&mut out, &data, &dims, &cdims, &vec![0; cdims.len()], es);
                out
            }
            Layout::Implicit(addr, cdims) => {
                let mut out = vec![0u8; total];
                let csize = prod(&cdims).saturating_mul(es as u64);
                let counts: Vec<u64> = dims.iter().zip(&cdims).map(|(d, c)| d.div_ceil((*c).max(1))).collect();
                let nchunks = prod(&counts);
                if nchunks.saturating_mul(csize) > self.d.len() as u64 {
                    return Err(bad("a dataset's chunks lie outside the file"));
                }
                for k in 0..nchunks {
                    let mut rest = k;
                    let mut off = vec![0u64; counts.len()];
                    for i in (0..counts.len()).rev() {
                        off[i] = (rest % counts[i]) * cdims[i];
                        rest /= counts[i];
                    }
                    let data = self.bytes(addr.checked_add(k * csize).ok_or_else(|| bad("a chunk lies outside the file"))?, csize)?;
                    place(&mut out, data, &dims, &cdims, &off, es);
                }
                out
            }
        };
        if raw.len() < total {
            return Err(bad("a dataset is shorter than its size"));
        }
        Ok((dims, t, raw))
    }
}

thread_local! {
    static CHUNK_RANK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Copy one chunk (C order, chunk dims `c`) into the array (dims `d`) at offset `off`.
fn place(out: &mut [u8], chunk: &[u8], d: &[u64], c: &[u64], off: &[u64], es: usize) {
    let n = d.len();
    if n == 0 {
        let len = es.min(chunk.len()).min(out.len());
        out[..len].copy_from_slice(&chunk[..len]);
        return;
    }
    if c.len() != n || off.len() != n || off.iter().zip(d).any(|(o, dd)| o >= dd) {
        return;
    }
    // a chunk is stored whole, edge chunks too: a shorter one is damaged
    if prod(c).saturating_mul(es as u64) > chunk.len() as u64 {
        return;
    }
    let run = c[n - 1].min(d[n - 1].saturating_sub(off[n - 1])) as usize;
    let mut idx = vec![0u64; n - 1];
    loop {
        if idx.iter().zip(off).zip(d).all(|((i, o), dd)| o.checked_add(*i).is_some_and(|x| x < *dd)) {
            let mut src = 0u64;
            let mut dst = 0u64;
            for k in 0..n - 1 {
                src = src * c[k] + idx[k];
                dst = dst * d[k] + off[k] + idx[k];
            }
            let src = (src * c[n - 1]) as usize * es;
            let dst = (dst * d[n - 1] + off[n - 1]) as usize * es;
            if let (Some(s), Some(t)) = (chunk.get(src..src + run * es), out.get_mut(dst..dst + run * es)) {
                t.copy_from_slice(s);
            }
        }
        // next outer index
        let mut k = n - 1;
        loop {
            if k == 0 {
                return;
            }
            k -= 1;
            idx[k] += 1;
            if idx[k] < c[k] {
                break;
            }
            idx[k] = 0;
            if k == 0 {
                return;
            }
        }
    }
}

/// Dims of a dataspace message, and whether it is the null dataspace.
fn dataspace(b: &[u8]) -> Result<(Vec<u64>, bool)> {
    let mut r = R::new(b, 0);
    let version = r.u8()?;
    let rank = r.u8()? as usize;
    let _flags = r.u8()?;
    let null = if version >= 2 {
        r.u8()? == 2
    } else {
        r.skip(5)?;
        false
    };
    let dims = (0..rank).map(|_| r.uint(8)).collect::<Result<Vec<_>>>()?;
    Ok((dims, null))
}

// ---------------------------------------------------------------- values

/// MATLAB's (rows, cols) from HDF5 dims, or why not (N-D).
fn matlab_shape(dims: &[u64]) -> std::result::Result<(usize, usize), String> {
    let m: Vec<u64> = dims.iter().rev().copied().collect();
    match m.len() {
        0 => Ok((1, 1)),
        1 => Ok((m[0] as usize, 1)),
        _ if m[2..].iter().all(|&x| x == 1) => Ok((m[0] as usize, m[1] as usize)),
        n => Err(format!("a {n}-D array ({}) of a class that is 2-D only in Numera (N-D works for numbers and logicals)", m.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("×"))),
    }
}

/// MATLAB's full shape (at least two sizes) from HDF5 dims.
fn matlab_dims(dims: &[u64]) -> Vec<usize> {
    let mut m: Vec<usize> = dims.iter().rev().map(|&x| x as usize).collect();
    while m.len() < 2 {
        m.push(1);
    }
    m
}

/// A numeric value of the class named by `MATLAB_class` (double when there is none).
fn class_value(class: Option<&str>, m: Matrix) -> Value {
    match class.and_then(NumClass::parse) {
        Some(c) => numtype::typed(c, &m),
        None => Value::Num(m),
    }
}

struct Reader<'a> {
    f: H5<'a>,
    depth: usize,
    /// Objects read so far, by address: groups that share children (allowed by HDF5, and
    /// a way to make a small file take exponential work) read each child once.
    memo: std::collections::HashMap<u64, Value>,
    /// Objects visited, against [`VISIT_BUDGET`].
    visits: usize,
}

impl<'a> Reader<'a> {
    fn new(f: H5<'a>) -> Reader<'a> {
        Reader { f, depth: 0, memo: Default::default(), visits: 0 }
    }
}

impl<'a> Reader<'a> {
    fn object(&mut self, addr: u64) -> Result<Read_> {
        if let Some(v) = self.memo.get(&addr) {
            return Ok(Read_::Val(v.clone()));
        }
        if self.depth > 32 {
            return Ok(Read_::Skip("nested too deeply".into()));
        }
        self.visits += 1;
        if self.visits > VISIT_BUDGET {
            return Err(bad(format!("the file has more than {VISIT_BUDGET} objects")));
        }
        numera_core::interrupt::check()?;
        self.depth += 1;
        let out = self.object_inner(addr);
        self.depth -= 1;
        if let Ok(Read_::Val(v)) = &out {
            self.memo.insert(addr, v.clone());
        }
        out
    }

    fn object_inner(&mut self, addr: u64) -> Result<Read_> {
        let msgs = self.f.header(addr)?;
        let attrs = self.f.attrs(&msgs)?;
        let attr_text = |name: &str| attrs.iter().find(|a| a.name == name).and_then(|a| self.f.text(&a.t, a.data).ok());
        let attr_num = |name: &str| attrs.iter().find(|a| a.name == name).and_then(|a| numbers(&a.t, a.data, a.t.size(), 0, 1).ok()).and_then(|v| v.first().copied());
        let class = attr_text("MATLAB_class");
        if attrs.iter().any(|a| a.name == "MATLAB_object_decode") {
            return Ok(Read_::Skip(format!("a MATLAB object ({}); save it as plain arrays or cellstr", class.as_deref().unwrap_or("?"))));
        }
        let is_dataset = msgs.iter().any(|m| m.ty == 0x08);
        if !is_dataset {
            let mut members = self.f.members(&msgs)?;
            // MATLAB_fields keeps the field order of structs (and so of tables)
            if let Some(a) = attrs.iter().find(|a| a.name == "MATLAB_fields") {
                let n = (prod(&a.dims) as usize).min(a.data.len() / 16);
                let order: Vec<String> = (0..n).filter_map(|k| a.data.get(k * 16..).and_then(|d| self.f.text(&a.t, d).ok())).collect();
                members.sort_by_key(|(name, _)| order.iter().position(|o| o == name).unwrap_or(usize::MAX));
            }
            if let Some(nrows) = attr_num("MATLAB_sparse") {
                return self.sparse(&members, nrows as usize, class.as_deref() == Some("logical"));
            }
            // an object Numera saved: a struct tagged with its class (never a table)
            if let Some(c) = attr_text("NUMERA_class") {
                return Ok(match self.group(members, class.is_some(), false)? {
                    Read_::Val(Value::Struct(mut st)) => {
                        Rc::make_mut(&mut st).class = Some(Rc::from(c.as_str()));
                        Read_::Val(Value::Struct(st))
                    }
                    other => other,
                });
            }
            return self.group(members, class.is_some(), true);
        }
        let (dims, t, raw) = self.f.dataset(&msgs)?;
        if attr_num("MATLAB_empty").is_some_and(|x| x != 0.0) {
            let n = prod(&dims) as usize;
            let size = numbers(&t, &raw, t.size(), 0, n).unwrap_or_default();
            let (r, c) = match size.as_slice() {
                [a, b, ..] => (*b as usize, *a as usize),
                _ => (0, 0),
            };
            return Ok(Read_::Val(match class.as_deref() {
                Some("char") => Value::Str(String::new()),
                Some("cell") => numera_core::strings::value(r, c, vec![]),
                Some("logical") => Value::Bool(Matrix::new(r, c, vec![])),
                _ => Value::Num(Matrix::new(r, c, vec![])),
            }));
        }
        // numbers, logicals and complex numbers may have any number of dimensions
        let mshape = matlab_dims(&dims);
        let n_all = numera_core::alloc::numel(&mshape)?;
        let numeric = matches!(t, Dtype::Int { .. } | Dtype::Float { .. } | Dtype::Compound { .. }) && class.as_deref() != Some("char");
        // a cell array may have any number of dimensions
        if t == Dtype::Ref && matches!(class.as_deref(), Some("cell") | None) {
            return self.cell(&raw, &mshape);
        }
        let (rows, cols) = match matlab_shape(&dims) {
            Ok(s) => s,
            Err(_) if numeric => (0, 0),
            Err(why) => return Ok(Read_::Skip(why)),
        };
        let n = rows * cols;
        match (&t, class.as_deref()) {
            (Dtype::Ref, c) => Ok(Read_::Skip(format!("references of class {}", c.unwrap_or("none")))),
            (_, Some("function_handle")) => Ok(Read_::Skip("a function handle".into())),
            (Dtype::Int { .. }, Some("char")) => {
                let units = numbers(&t, &raw, t.size(), 0, n)?;
                let row = |r: usize| -> String { char::decode_utf16((0..cols).map(|k| units.get(k * rows + r).copied().unwrap_or(0.0) as u16)).map(|c| c.unwrap_or('\u{fffd}')).collect() };
                Ok(Read_::Val(if rows <= 1 { Value::Str(row(0)) } else { numera_core::strings::value(rows, 1, (0..rows).map(|r| row(r).trim_end().to_string()).collect()) }))
            }
            (Dtype::Str { size }, _) => {
                let texts = (0..n).map(|k| self.f.text(&t, raw.get(k * size..(k + 1) * size).ok_or_else(|| bad("a text dataset is short"))?)).collect::<Result<Vec<_>>>()?;
                Ok(Read_::Val(if n == 1 { Value::Str(texts[0].clone()) } else { numera_core::strings::value(rows, cols, texts) }))
            }
            (Dtype::VlenStr, _) => {
                // C order of the reversed dims is column-major order of the MATLAB shape
                let texts = (0..n).map(|k| self.f.text(&t, raw.get(k * 16..).ok_or_else(|| bad("a text dataset is short"))?)).collect::<Result<Vec<_>>>()?;
                Ok(Read_::Val(if n == 1 { Value::Str(texts[0].clone()) } else { numera_core::strings::value(rows, cols, texts) }))
            }
            // int64/uint64 read exactly (beyond 2^53 a double is not)
            (Dtype::Int { size: 8, signed, be }, _) if class.as_deref().and_then(NumClass::parse).is_some_and(NumClass::is_wide) => {
                let c = class.as_deref().and_then(NumClass::parse).expect("a class");
                let vals = (0..n_all)
                    .map(|k| {
                        let mut b: [u8; 8] = raw.get(k * 8..k * 8 + 8).ok_or_else(|| bad("a dataset is shorter than its size"))?.try_into().expect("8 bytes");
                        if *be {
                            b.reverse();
                        }
                        Ok(if *signed { i64::from_le_bytes(b) as i128 } else { u64::from_le_bytes(b) as i128 })
                    })
                    .collect::<Result<Vec<i128>>>()?;
                Ok(Read_::Val(Value::Typed(Rc::new(numtype::TypedArray::from_exact(c, &mshape, vals)))))
            }
            (Dtype::Int { .. } | Dtype::Float { .. }, _) => {
                let m = Matrix::nd(&mshape, numbers(&t, &raw, t.size(), 0, n_all)?);
                Ok(Read_::Val(if class.as_deref() == Some("logical") { Value::Bool(m.map(|x| (x != 0.0) as u8 as f64)) } else { class_value(class.as_deref(), m) }))
            }
            (Dtype::Compound { size, .. }, _) => match t.complex() {
                Some((mt, ro, io)) => {
                    let re = numbers(mt, &raw, *size, ro, n_all)?;
                    let im = numbers(mt, &raw, *size, io, n_all)?;
                    Ok(Read_::Val(numera_core::complex::complex_val(Matrix::nd(&mshape, re), Matrix::nd(&mshape, im))))
                }
                None => Ok(Read_::Skip("a compound type other than complex numbers".into())),
            },
            (Dtype::Other { class, .. }, _) => Ok(Read_::Skip(format!("data of HDF5 type class {class}"))),
            (Dtype::VlenSeq(_), _) => Ok(Read_::Skip("variable-length sequences".into())),
        }
    }

    fn cell(&mut self, raw: &[u8], shape: &[usize]) -> Result<Read_> {
        let n: usize = shape.iter().product();
        let (rows, cols) = (shape[0], n / shape[0].max(1));
        let mut vals = Vec::with_capacity(n);
        for k in 0..n {
            let addr = le(raw.get(k * 8..k * 8 + 8).ok_or_else(|| bad("a cell array is short"))?);
            if self.f.undef(addr) || addr == 0 {
                vals.push(Value::Num(Matrix::new(0, 0, vec![])));
                continue;
            }
            match self.object(addr)? {
                Read_::Val(v) => vals.push(v),
                Read_::Skip(why) => return Ok(Read_::Skip(format!("a cell array that holds {why}"))),
            }
        }
        // text only: a string array, like the v5 reader
        if shape.len() == 2 && vals.iter().all(|v| matches!(v, Value::Str(_)) || matches!(v, Value::Num(m) if m.is_empty())) {
            let texts = vals.into_iter().map(|v| if let Value::Str(s) = v { s } else { String::new() }).collect();
            return Ok(Read_::Val(numera_core::strings::value(rows, cols, texts)));
        }
        Ok(Read_::Val(Value::Cell(Rc::new(CellArray::nd(shape, vals)))))
    }

    fn sparse(&mut self, members: &[(String, u64)], nrows: usize, logical: bool) -> Result<Read_> {
        let get = |me: &mut Self, name: &str| -> Result<Vec<f64>> {
            match members.iter().find(|(n, _)| n == name) {
                Some((_, a)) => {
                    let msgs = me.f.header(*a)?;
                    let (dims, t, raw) = me.f.dataset(&msgs)?;
                    let n = prod(&dims) as usize;
                    match t {
                        Dtype::Int { .. } | Dtype::Float { .. } => numbers(&t, &raw, t.size(), 0, n),
                        _ => Ok(vec![]),
                    }
                }
                None => Ok(vec![]),
            }
        };
        let jc = get(self, "jc")?;
        let ir = get(self, "ir")?;
        let data = get(self, "data")?;
        let ncols = jc.len().saturating_sub(1);
        if nrows.saturating_mul(ncols) > 50_000_000 {
            return Ok(Read_::Skip(format!("a {nrows}×{ncols} sparse matrix, too large to make dense")));
        }
        let mut m = Matrix::zeros(nrows, ncols);
        for c in 0..ncols {
            let (lo, hi) = (jc[c] as usize, (jc[c + 1] as usize).min(ir.len()));
            for (k, &r) in ir.iter().enumerate().take(hi).skip(lo) {
                let r = r as usize;
                if r < nrows {
                    m.data[c * nrows + r] = if logical { 1.0 } else { data.get(k).copied().unwrap_or(1.0) };
                }
            }
        }
        Ok(Read_::Val(if logical { Value::Bool(m) } else { Value::Num(m) }))
    }

    /// A group as a struct; a MATLAB struct of equal-length column vectors as a table
    /// (how tables are saved). Struct arrays (fields of references) become struct arrays.
    fn group(&mut self, members: Vec<(String, u64)>, matlab: bool, table_ok: bool) -> Result<Read_> {
        let mut fields = Vec::new();
        let mut arrays: Vec<(String, Vec<Value>, Vec<usize>)> = Vec::new();
        for (name, addr) in members {
            if name.starts_with('#') {
                continue;
            }
            // a struct array stores each field as references without MATLAB_class
            let msgs = self.f.header(addr)?;
            if matlab && msgs.iter().any(|m| m.ty == 0x08) {
                let attrs = self.f.attrs(&msgs)?;
                if !attrs.iter().any(|a| a.name == "MATLAB_class") {
                    let (dims, t, raw) = self.f.dataset(&msgs)?;
                    if t == Dtype::Ref {
                        let shape = matlab_dims(&dims);
                        let mut vals = Vec::new();
                        for k in 0..shape.iter().product::<usize>() {
                            match self.object(le(raw.get(k * 8..k * 8 + 8).ok_or_else(|| bad("a struct array is short"))?))? {
                                Read_::Val(v) => vals.push(v),
                                Read_::Skip(why) => return Ok(Read_::Skip(format!("a struct array whose field `{name}` holds {why}"))),
                            }
                        }
                        arrays.push((name, vals, shape));
                        continue;
                    }
                }
            }
            match self.object(addr)? {
                Read_::Val(v) => fields.push((identifier(&name), v)),
                Read_::Skip(why) => return Ok(Read_::Skip(format!("a struct whose field `{name}` is {why}"))),
            }
        }
        if !arrays.is_empty() {
            let shape = arrays[0].2.clone();
            if !fields.is_empty() || arrays.iter().any(|a| a.2 != shape) {
                return Ok(Read_::Skip("a struct array with fields of different sizes".into()));
            }
            let names: Vec<String> = arrays.iter().map(|a| identifier(&a.0)).collect();
            let n: usize = shape.iter().product();
            let elems = (0..n).map(|k| arrays.iter().map(|a| a.1[k].clone()).collect()).collect();
            let st = StructArray { nd: Vec::new(), class: None, rows: shape[0], cols: n / shape[0].max(1), fields: names, elems };
            return Ok(Read_::Val(numera_core::containers::struct_val(st.with_dims(&shape))));
        }
        if matlab && table_ok && !fields.is_empty() {
            let cols: Option<Vec<Column>> = fields.iter().map(|(_, v)| column_of(v)).collect();
            if let Some(cols) = cols {
                let len = cols[0].len();
                if len > 1 && cols.iter().all(|c| c.len() == len) {
                    let names = fields.iter().map(|f| f.0.clone()).collect();
                    return Ok(Read_::Val(Value::Table(Rc::new(Table::new(names, cols)?))));
                }
            }
        }
        Ok(Read_::Val(numera_core::containers::struct_val(StructArray::scalar(fields))))
    }
}

/// A table column from a vector value.
fn column_of(v: &Value) -> Option<Column> {
    let vector = |r: usize, c: usize| r <= 1 || c <= 1;
    match v {
        Value::Num(m) | Value::Bool(m) if vector(m.rows, m.cols) && m.cols == 1 => Some(Column::Num(m.data.to_vec())),
        Value::Strs(s) if vector(s.rows, s.cols) && s.cols == 1 => Some(Column::Str(s.data.clone())),
        _ => None,
    }
}

fn identifier(n: &str) -> String {
    let mut s: String = n.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        s.insert(0, 'x');
    }
    s.chars().take(63).collect()
}

/// Every top-level variable of an HDF5 or MAT v7.3 file, and a note for each one skipped.
pub fn read(bytes: &[u8]) -> Result<numera_core::data::Loaded> {
    let (f, root) = H5::open(bytes)?;
    let mut rd = Reader::new(f);
    let msgs = rd.f.header(root)?;
    let members = rd.f.members(&msgs)?;
    let (mut vars, mut skipped) = (Vec::new(), Vec::new());
    for (name, addr) in members {
        if name.starts_with('#') {
            continue;
        }
        match rd.object(addr) {
            Ok(Read_::Val(v)) => vars.push((identifier(&name), v)),
            Ok(Read_::Skip(why)) => skipped.push(format!("{name}: {why}")),
            Err(e) => skipped.push(format!("{name}: {}", e.message)),
        }
    }
    Ok((vars, skipped))
}

// ---------------------------------------------------------------- writing

/// What a value becomes in the file.
enum Node {
    Data { dims: Vec<u64>, t: Vec<u8>, data: Vec<u8>, attrs: Vec<Vec<u8>> },
    /// A dataset of references to these nodes (stored in /#refs#), with attributes.
    Refs { dims: Vec<u64>, items: Vec<Node>, attrs: Vec<Vec<u8>> },
    Group { members: Vec<(String, Node)>, attrs: Vec<Vec<u8>> },
}

fn dt_double() -> Vec<u8> {
    let mut b = vec![0x11, 0x20, 0x3f, 0x00];
    b.extend(8u32.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend(64u16.to_le_bytes());
    b.extend([52, 11, 0, 52]);
    b.extend(1023u32.to_le_bytes());
    b
}

fn dt_single() -> Vec<u8> {
    let mut b = vec![0x11, 0x20, 0x1f, 0x00];
    b.extend(4u32.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend(32u16.to_le_bytes());
    b.extend([23, 8, 0, 23]);
    b.extend(127u32.to_le_bytes());
    b
}

/// HDF5 dims (reversed) of an array's MATLAB shape.
fn h5_dims(m: &Matrix) -> Vec<u64> {
    m.dims().iter().rev().map(|&x| x as u64).collect()
}

fn dt_uint(size: u32, signed: bool) -> Vec<u8> {
    let mut b = vec![0x10, if signed { 0x08 } else { 0 }, 0, 0];
    b.extend(size.to_le_bytes());
    b.extend(0u16.to_le_bytes());
    b.extend(((size * 8) as u16).to_le_bytes());
    b
}

fn dt_ref() -> Vec<u8> {
    let mut b = vec![0x17, 0, 0, 0];
    b.extend(8u32.to_le_bytes());
    b
}

fn dt_complex() -> Vec<u8> {
    let mut b = vec![0x16, 2, 0, 0];
    b.extend(16u32.to_le_bytes());
    for (name, off) in [("real", 0u32), ("imag", 8)] {
        let mut n = name.as_bytes().to_vec();
        n.resize(8, 0);
        b.extend(n);
        b.extend(off.to_le_bytes());
        b.extend([0u8; 4]);
        b.extend([0u8; 8]);
        b.extend([0u8; 16]);
        b.extend(dt_double());
    }
    b
}

fn dataspace_msg(dims: &[u64]) -> Vec<u8> {
    let mut b = vec![1, dims.len() as u8, 0, 0, 0, 0, 0, 0];
    for d in dims {
        b.extend(d.to_le_bytes());
    }
    b
}

/// A version 1 attribute message.
fn attr(name: &str, t: Vec<u8>, dims: &[u64], data: Vec<u8>) -> Vec<u8> {
    let ds = dataspace_msg(dims);
    let mut b = vec![1, 0];
    b.extend(((name.len() + 1) as u16).to_le_bytes());
    b.extend((t.len() as u16).to_le_bytes());
    b.extend((ds.len() as u16).to_le_bytes());
    let mut n = name.as_bytes().to_vec();
    n.resize(pad8(name.len() + 1), 0);
    b.extend(n);
    let tl = t.len();
    b.extend(t);
    b.resize(b.len() + pad8(tl) - tl, 0);
    b.extend(ds);
    b.extend(data);
    b
}

fn class_attr(class: &str) -> Vec<u8> {
    let mut t = vec![0x13, 0, 0, 0];
    t.extend((class.len() as u32).to_le_bytes());
    attr("MATLAB_class", t, &[], class.as_bytes().to_vec())
}

/// A struct's attributes: MATLAB_class "struct", and for an object of a user class its
/// class as NUMERA_class (MATLAB reads it as a plain struct; Numera gives the object back).
fn struct_attrs(s: &StructArray) -> Vec<Vec<u8>> {
    let mut a = vec![class_attr("struct")];
    if let Some(c) = &s.class {
        let mut t = vec![0x13, 0, 0, 0];
        t.extend((c.len() as u32).to_le_bytes());
        a.push(attr("NUMERA_class", t, &[], c.as_bytes().to_vec()));
    }
    a
}

fn int_attr(name: &str, v: i32) -> Vec<u8> {
    attr(name, dt_uint(4, true), &[], v.to_le_bytes().to_vec())
}

fn doubles(v: &[f64]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn empty_node(class: &str, rows: usize, cols: usize) -> Node {
    Node::Data { dims: vec![2], t: dt_uint(8, false), data: [cols as u64, rows as u64].iter().flat_map(|x| x.to_le_bytes()).collect(), attrs: vec![class_attr(class), int_attr("MATLAB_empty", 1)] }
}

fn num_node(m: &Matrix) -> Node {
    if m.is_empty() {
        return empty_node("double", m.rows, m.cols);
    }
    Node::Data { dims: h5_dims(m), t: dt_double(), data: doubles(&m.data), attrs: vec![class_attr("double")] }
}

fn typed_node(t: &numtype::TypedArray) -> Node {
    let m = &t.m;
    let name = t.class.name();
    if m.is_empty() {
        return empty_node(name, m.rows, m.cols);
    }
    let size = (t.class.bits() / 8) as usize;
    let (dt, data): (Vec<u8>, Vec<u8>) = match t.class {
        NumClass::Single => (dt_single(), m.data.iter().flat_map(|&x| (x as f32).to_le_bytes()).collect()),
        // int64/uint64 exactly
        c if c.is_wide() => (
            dt_uint(8, c.is_signed()),
            (0..m.data.len()).flat_map(|k| if c.is_signed() { (t.exact_at(k) as i64).to_le_bytes() } else { (t.exact_at(k) as u64).to_le_bytes() }).collect(),
        ),
        c if c.is_signed() => (dt_uint(size as u32, true), m.data.iter().flat_map(|&x| (x as i64).to_le_bytes()[..size].to_vec()).collect()),
        _ => (dt_uint(size as u32, false), m.data.iter().flat_map(|&x| (x as u64).to_le_bytes()[..size].to_vec()).collect()),
    };
    Node::Data { dims: h5_dims(m), t: dt, data, attrs: vec![class_attr(name)] }
}

fn str_node(s: &str) -> Node {
    let units: Vec<u16> = s.encode_utf16().collect();
    if units.is_empty() {
        return empty_node("char", 0, 0);
    }
    Node::Data { dims: vec![units.len() as u64, 1], t: dt_uint(2, false), data: units.iter().flat_map(|u| u.to_le_bytes()).collect(), attrs: vec![class_attr("char"), int_attr("MATLAB_int_decode", 2)] }
}

fn column_value(c: &Column) -> Value {
    match c {
        Column::Num(v) => Value::Num(Matrix::col_vec(v.clone())),
        Column::Str(v) => numera_core::strings::value(v.len(), 1, v.clone()),
        Column::Time(k, v) => numera_core::time::value(*k, Matrix::col_vec(v.clone())),
        Column::Complex(re, im) => Column::complex_value(re, im),
    }
}

/// The node of a value, or None for values a MAT file cannot hold.
fn node(v: &Value) -> Option<Node> {
    Some(match v {
        Value::Num(m) => num_node(m),
        Value::Typed(t) => typed_node(t),
        Value::Bool(m) => {
            if m.is_empty() {
                return Some(empty_node("logical", m.rows, m.cols));
            }
            Node::Data { dims: h5_dims(m), t: dt_uint(1, false), data: m.data.iter().map(|&x| (x != 0.0) as u8).collect(), attrs: vec![class_attr("logical"), int_attr("MATLAB_int_decode", 1)] }
        }
        Value::Complex(z) => Node::Data {
            dims: h5_dims(&z.re),
            t: dt_complex(),
            data: z.re.data.iter().zip(&z.im.data).flat_map(|(r, i)| r.to_le_bytes().into_iter().chain(i.to_le_bytes())).collect(),
            attrs: vec![class_attr("double")],
        },
        Value::Time(t) => {
            // clock times: datetimes as datenums, durations in seconds (like the v5 writer)
            let m = match t.kind {
                TimeKind::Datetime => t.local().map(|s| s / DAY + 719_529.0),
                TimeKind::Duration => t.secs.clone(),
            };
            num_node(&m)
        }
        Value::Str(s) | Value::Char(s) => str_node(s),
        Value::Strs(a) => {
            if a.data.is_empty() {
                return Some(empty_node("cell", a.rows, a.cols));
            }
            Node::Refs { dims: vec![a.cols as u64, a.rows as u64], items: a.data.iter().map(|s| str_node(s)).collect(), attrs: vec![class_attr("cell")] }
        }
        Value::Cell(c) => {
            if c.data.is_empty() {
                return Some(empty_node("cell", c.rows, c.cols));
            }
            Node::Refs { dims: c.dims().iter().rev().map(|&d| d as u64).collect(), items: c.data.iter().map(node).collect::<Option<_>>()?, attrs: vec![class_attr("cell")] }
        }
        Value::Table(t) => Node::Group {
            members: t.names.iter().zip(&t.cols).map(|(n, c)| node(&column_value(c)).map(|x| (identifier(n), x))).collect::<Option<_>>()?,
            attrs: vec![class_attr("struct")],
        },
        Value::Struct(s) if s.rows * s.cols == 1 => Node::Group {
            members: s.fields.iter().zip(&s.elems[0]).map(|(n, v)| node(v).map(|x| (identifier(n), x))).collect::<Option<_>>()?,
            attrs: struct_attrs(s),
        },
        // a struct array: each field a dataset of references, one per element, as MATLAB writes it
        Value::Struct(s) if s.numel() > 1 => {
            let dims: Vec<u64> = s.dims().iter().rev().map(|&d| d as u64).collect();
            Node::Group {
                members: (0..s.fields.len())
                    .map(|k| Some((identifier(&s.fields[k]), Node::Refs { dims: dims.clone(), items: s.elems.iter().map(|e| node(&e[k])).collect::<Option<_>>()?, attrs: vec![] })))
                    .collect::<Option<_>>()?,
                attrs: struct_attrs(s),
            }
        }
        _ => return None,
    })
}

struct Writer {
    buf: Vec<u8>,
    leaf_k: usize,
    refs: Vec<(String, u64)>,
}

/// The `MATLAB_fields` attribute: field names as variable-length sequences of characters,
/// in a global heap collection written now.
fn fields_attr(w: &mut Writer, names: &[String]) -> Vec<u8> {
    let mut objs = Vec::new();
    for (k, n) in names.iter().enumerate() {
        objs.extend(((k + 1) as u16).to_le_bytes());
        objs.extend(0u16.to_le_bytes());
        objs.extend([0u8; 4]);
        objs.extend((n.len() as u64).to_le_bytes());
        objs.extend(n.as_bytes());
        objs.resize(pad8(objs.len()), 0);
    }
    let size = (16 + objs.len() + 16).max(4096);
    let mut g = b"GCOL".to_vec();
    g.extend([1, 0, 0, 0]);
    g.extend((size as u64).to_le_bytes());
    g.extend(objs);
    // the free space: object 0
    let free = size - g.len();
    g.extend([0u8; 8]);
    g.extend((free as u64).to_le_bytes());
    g.resize(size, 0);
    let addr = w.alloc(&g);
    let mut t = vec![0x19, 0, 0, 0];
    t.extend(16u32.to_le_bytes());
    t.extend([0x13, 0, 0, 0]);
    t.extend(1u32.to_le_bytes());
    let mut data = Vec::new();
    for (k, n) in names.iter().enumerate() {
        data.extend((n.len() as u32).to_le_bytes());
        data.extend(addr.to_le_bytes());
        data.extend(((k + 1) as u32).to_le_bytes());
    }
    attr("MATLAB_fields", t, &[names.len() as u64], data)
}

const INTERNAL_K: usize = 16;

impl Writer {
    fn alloc(&mut self, bytes: &[u8]) -> u64 {
        let at = self.buf.len();
        self.buf.extend(bytes);
        self.buf.resize(pad8(self.buf.len()), 0);
        at as u64
    }

    /// A version 1 object header with these messages (type, data).
    fn header(&mut self, msgs: &[(u16, Vec<u8>)]) -> u64 {
        let mut body = Vec::new();
        for (ty, data) in msgs {
            let len = pad8(data.len());
            body.extend(ty.to_le_bytes());
            body.extend((len as u16).to_le_bytes());
            body.push(if *ty == 0x05 || *ty == 0x03 { 1 } else { 0 });
            body.extend([0, 0, 0]);
            body.extend(data);
            body.resize(body.len() + len - data.len(), 0);
        }
        let mut h = vec![1, 0];
        h.extend((msgs.len() as u16).to_le_bytes());
        h.extend(1u32.to_le_bytes());
        h.extend((body.len() as u32).to_le_bytes());
        h.extend([0u8; 4]);
        h.extend(body);
        self.alloc(&h)
    }

    fn dataset(&mut self, dims: &[u64], t: &[u8], data: &[u8], attrs: &[Vec<u8>]) -> u64 {
        let addr = if data.is_empty() { UNDEF } else { self.alloc(data) };
        let mut layout = vec![3, 1];
        layout.extend(addr.to_le_bytes());
        layout.extend((data.len() as u64).to_le_bytes());
        let mut msgs = vec![(0x01, dataspace_msg(dims)), (0x03, t.to_vec()), (0x05, vec![1, 2, 2, 1, 0, 0, 0, 0]), (0x08, layout)];
        msgs.extend(attrs.iter().map(|a| (0x0C, a.clone())));
        self.header(&msgs)
    }

    fn write(&mut self, n: &Node) -> u64 {
        match n {
            Node::Data { dims, t, data, attrs } => self.dataset(dims, t, data, attrs),
            Node::Refs { dims, items, attrs } => {
                let mut data = Vec::new();
                for it in items {
                    let a = self.write(it);
                    let name = ref_name(self.refs.len());
                    self.refs.push((name, a));
                    data.extend(a.to_le_bytes());
                }
                self.dataset(dims, &dt_ref(), &data, attrs)
            }
            Node::Group { members, attrs } => {
                let entries: Vec<(String, u64)> = members.iter().map(|(name, m)| (name.clone(), self.write(m))).collect();
                let mut attrs = attrs.clone();
                if !members.is_empty() {
                    let names: Vec<String> = members.iter().map(|m| m.0.clone()).collect();
                    attrs.push(fields_attr(self, &names));
                }
                self.group(entries, &attrs).0
            }
        }
    }

    /// A symbol-table group: (object header, B-tree, local heap) addresses.
    fn group(&mut self, mut entries: Vec<(String, u64)>, attrs: &[Vec<u8>]) -> (u64, u64, u64) {
        entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        entries.dedup_by(|a, b| a.0 == b.0);
        // local heap: "" at 0, then the names
        let mut seg = vec![0u8; 8];
        let mut offs = Vec::new();
        for (name, _) in &entries {
            offs.push(seg.len() as u64);
            seg.extend(name.as_bytes());
            seg.push(0);
            seg.resize(pad8(seg.len()), 0);
        }
        let seg_addr = self.alloc(&seg);
        let mut heap = b"HEAP".to_vec();
        heap.extend([0, 0, 0, 0]);
        heap.extend((seg.len() as u64).to_le_bytes());
        heap.extend(UNDEF.to_le_bytes());
        heap.extend(seg_addr.to_le_bytes());
        let heap_addr = self.alloc(&heap);
        // one symbol node per 2K entries, under one B-tree node
        let cap = 2 * self.leaf_k;
        let mut children = Vec::new();
        for (chunk, chunk_offs) in entries.chunks(cap).zip(offs.chunks(cap)) {
            let mut s = b"SNOD".to_vec();
            s.extend([1, 0]);
            s.extend((chunk.len() as u16).to_le_bytes());
            for ((_, addr), off) in chunk.iter().zip(chunk_offs) {
                s.extend(off.to_le_bytes());
                s.extend(addr.to_le_bytes());
                s.extend([0u8; 24]);
            }
            s.resize(8 + cap * 40, 0);
            children.push((self.alloc(&s), *chunk_offs.last().expect("a name")));
        }
        let mut t = b"TREE".to_vec();
        t.extend([0, 0]);
        t.extend((children.len() as u16).to_le_bytes());
        t.extend(UNDEF.to_le_bytes());
        t.extend(UNDEF.to_le_bytes());
        t.extend(0u64.to_le_bytes());
        for (addr, last) in &children {
            t.extend(addr.to_le_bytes());
            t.extend(last.to_le_bytes());
        }
        t.resize(24 + (2 * INTERNAL_K + 1) * 8 + 2 * INTERNAL_K * 8, 0);
        let tree_addr = self.alloc(&t);
        let mut stab = tree_addr.to_le_bytes().to_vec();
        stab.extend(heap_addr.to_le_bytes());
        let mut msgs = vec![(0x11, stab)];
        msgs.extend(attrs.iter().map(|a| (0x0C, a.clone())));
        (self.header(&msgs), tree_addr, heap_addr)
    }
}

fn ref_name(k: usize) -> String {
    // a, b, …, z, ba, bb, … like MATLAB
    let mut k = k;
    let mut s = Vec::new();
    loop {
        s.push(b'a' + (k % 26) as u8);
        k /= 26;
        if k == 0 {
            break;
        }
    }
    s.reverse();
    String::from_utf8(s).expect("ascii")
}

fn max_members(n: &Node) -> usize {
    match n {
        Node::Data { .. } => 0,
        Node::Refs { items, .. } => items.len().max(items.iter().map(max_members).max().unwrap_or(0)),
        Node::Group { members, .. } => members.len().max(members.iter().map(|m| max_members(&m.1)).max().unwrap_or(0)),
    }
}

fn count_refs(n: &Node) -> usize {
    match n {
        Node::Data { .. } => 0,
        Node::Refs { items, .. } => items.len() + items.iter().map(count_refs).sum::<usize>(),
        Node::Group { members, .. } => members.iter().map(|m| count_refs(&m.1)).sum(),
    }
}

/// An HDF5 file of these variables; with `mat`, after the 512-byte MAT v7.3 header.
/// Returns the bytes and a note for each value skipped.
pub fn write(vars: &[numera_core::data::Var], mat: bool) -> (Vec<u8>, Vec<String>) {
    let mut nodes = Vec::new();
    let mut skipped = Vec::new();
    for (name, v) in vars {
        match node(v) {
            Some(n) => nodes.push((identifier(name), n)),
            None => skipped.push(format!("{name} ({})", v.type_name())),
        }
    }
    let biggest = nodes.len().max(nodes.iter().map(|n| max_members(&n.1)).max().unwrap_or(0)).max(nodes.iter().map(|n| count_refs(&n.1)).sum());
    let leaf_k = biggest.div_ceil(2).clamp(4, 1 << 15);
    let mut w = Writer { buf: vec![0; 96], leaf_k, refs: Vec::new() };
    let mut entries: Vec<(String, u64)> = nodes.iter().map(|(n, node)| (n.clone(), w.write(node))).collect();
    if !w.refs.is_empty() {
        let refs = std::mem::take(&mut w.refs);
        entries.push(("#refs#".into(), w.group(refs, &[]).0));
    }
    (assemble(w, entries, mat), skipped)
}

/// The file: superblock, root group with `entries`, and the MAT header when `mat`.
fn assemble(mut w: Writer, entries: Vec<(String, u64)>, mat: bool) -> Vec<u8> {
    let leaf_k = w.leaf_k;
    let (root, tree, heap) = w.group(entries, &[]);
    let eof = w.buf.len() as u64;
    let base: u64 = if mat { 512 } else { 0 };
    let mut sb = SIGNATURE.to_vec();
    sb.extend([0, 0, 0, 0, 0, 8, 8, 0]);
    sb.extend((leaf_k as u16).to_le_bytes());
    sb.extend((INTERNAL_K as u16).to_le_bytes());
    sb.extend(0u32.to_le_bytes());
    sb.extend(base.to_le_bytes());
    sb.extend(UNDEF.to_le_bytes());
    sb.extend(eof.to_le_bytes());
    sb.extend(UNDEF.to_le_bytes());
    // root symbol table entry, cached B-tree and heap
    sb.extend(0u64.to_le_bytes());
    sb.extend(root.to_le_bytes());
    sb.extend(1u32.to_le_bytes());
    sb.extend(0u32.to_le_bytes());
    sb.extend(tree.to_le_bytes());
    sb.extend(heap.to_le_bytes());
    w.buf[..96].copy_from_slice(&sb);
    let mut out = Vec::new();
    if mat {
        let text = format!("MATLAB 7.3 MAT-file, Platform: {}, Created by: Numera {} HDF5 schema 1.00 .", std::env::consts::OS, env!("CARGO_PKG_VERSION"));
        let mut head = text.into_bytes();
        head.resize(116, b' ');
        out.extend(head);
        out.extend([0u8; 8]);
        out.extend(0x0200u16.to_le_bytes());
        out.extend(b"IM");
        out.resize(512, 0);
    }
    out.extend(w.buf);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CR-4: groups that share children made a 1 KB file take exponential work.
    #[test]
    fn shared_children_are_read_once() {
        let mut w = Writer { buf: vec![0; 96], leaf_k: 4, refs: Vec::new() };
        let mut prev = w.write(&num_node(&Matrix::scalar(1.0)));
        for _ in 0..30 {
            prev = w.group(vec![("a".into(), prev), ("b".into(), prev)], &[]).0;
        }
        let file = assemble(w, vec![("top".into(), prev)], false);
        assert!(file.len() < 64_000, "{}", file.len());
        let t = std::time::Instant::now();
        let (vars, _) = read(&file).unwrap();
        assert!(t.elapsed().as_secs_f64() < 5.0, "took {:?}", t.elapsed());
        assert_eq!(vars.len(), 1);
    }

    /// CR-4: damaged files give errors, never panics (an unchecked name offset panicked).
    #[test]
    fn damaged_files_do_not_panic() {
        let vars: Vec<(String, Value)> = vec![
            ("m".into(), Value::Num(Matrix::new(2, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]))),
            ("s".into(), Value::Str("hello".into())),
            ("c".into(), numera_core::containers::cell_val(numera_core::containers::CellArray::row(vec![Value::scalar(1.0), Value::Str("x".into())]))),
            ("st".into(), numera_core::containers::struct_val(StructArray::scalar(vec![("a".into(), Value::scalar(2.0)), ("b".into(), Value::Str("t".into()))]))),
            ("n".into(), numtype::typed(NumClass::Int16, &Matrix::row_vec(vec![1.0, -2.0, 3.0]))),
        ];
        let (good, _) = write(&vars, true);
        assert_eq!(read(&good).unwrap().0.len(), 5);
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..4000 {
            let mut f = good.clone();
            for _ in 0..1 + round % 4 {
                let at = 512 + (next() as usize) % (f.len() - 512);
                f[at] = match next() % 4 {
                    0 => 0xff,
                    1 => 0,
                    _ => next() as u8,
                };
            }
            if round % 10 == 0 {
                f.truncate((next() as usize) % f.len());
            }
            let r = std::panic::catch_unwind(|| read(&f).map(|_| ()));
            assert!(r.is_ok(), "round {round} panicked");
        }
    }

    fn round_trip(vars: Vec<(String, Value)>, mat: bool) -> (Vec<(String, Value)>, Vec<String>) {
        let (bytes, skipped) = write(&vars, mat);
        assert!(skipped.is_empty(), "{skipped:?}");
        if mat {
            assert_eq!(&bytes[512..520], SIGNATURE);
            assert_eq!(&bytes[126..128], b"IM");
        }
        read(&bytes).unwrap()
    }

    fn get<'a>(vars: &'a [(String, Value)], name: &str) -> &'a Value {
        &vars.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {name} in {:?}", vars.iter().map(|v| &v.0).collect::<Vec<_>>())).1
    }

    #[test]
    fn values_round_trip() {
        let mut t = Table::new(vec!["x".into(), "name".into()], vec![Column::Num(vec![1.0, 2.0, 3.0]), Column::Str(vec!["a".into(), "b".into(), "c".into()])]).unwrap();
        t.names[1] = "name".into();
        let cell = Value::Cell(Rc::new(CellArray { nd: Vec::new(), rows: 1, cols: 2, data: vec![Value::scalar(5.0), Value::Str("five".into())] }));
        let s = numera_core::containers::struct_val(StructArray::scalar(vec![("a".into(), Value::scalar(1.0)), ("b".into(), Value::Str("text".into()))]));
        let vars = vec![
            ("A".to_string(), Value::Num(Matrix::new(2, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, f64::NAN]))),
            ("ok".into(), Value::Bool(Matrix::new(1, 2, vec![1.0, 0.0]))),
            ("s".into(), Value::Str("héllo ∑".into())),
            ("e".into(), Value::Str(String::new())),
            ("E".into(), Value::Num(Matrix::new(0, 3, vec![]))),
            ("names".into(), numera_core::strings::value(1, 2, vec!["a".into(), "".into()])),
            ("z".into(), numera_core::complex::complex_val(Matrix::row_vec(vec![1.0, 2.0]), Matrix::row_vec(vec![0.5, -1.0]))),
            ("T".into(), Value::Table(Rc::new(t))),
            ("c".into(), cell),
            ("st".into(), s),
        ];
        for mat in [true, false] {
            let (back, skipped) = round_trip(vars.clone(), mat);
            assert!(skipped.is_empty(), "{skipped:?}");
            let Value::Num(a) = get(&back, "A") else { panic!() };
            assert_eq!((a.rows, a.cols), (2, 3));
            assert_eq!(&a.data[..5], &[1.0, 2.0, 3.0, 4.0, 5.0]);
            assert!(a.data[5].is_nan());
            assert!(matches!(get(&back, "ok"), Value::Bool(m) if m.data == vec![1.0, 0.0] && m.cols == 2));
            assert!(matches!(get(&back, "s"), Value::Str(s) if s == "héllo ∑"));
            assert!(matches!(get(&back, "e"), Value::Str(s) if s.is_empty()));
            assert!(matches!(get(&back, "E"), Value::Num(m) if (m.rows, m.cols) == (0, 3)));
            assert!(matches!(get(&back, "names"), Value::Strs(s) if s.data == vec!["a", ""] && s.cols == 2));
            assert!(matches!(get(&back, "z"), Value::Complex(z) if z.im.data == vec![0.5, -1.0]));
            assert!(matches!(get(&back, "T"), Value::Table(t) if t.names == vec!["x", "name"]), "field order kept");
            assert!(matches!(get(&back, "c"), Value::Cell(c) if c.data.len() == 2 && matches!(&c.data[1], Value::Str(s) if s == "five")));
            assert!(matches!(get(&back, "st"), Value::Struct(s) if s.fields == vec!["a", "b"]));
        }
    }

    #[test]
    fn nd_arrays_and_integer_classes_round_trip() {
        let nd = Matrix::nd(&[2, 3, 4], (0..24).map(f64::from).collect());
        let vars = vec![
            ("N".to_string(), Value::Num(nd.clone())),
            ("L".into(), Value::Bool(Matrix::nd(&[1, 2, 2], vec![1.0, 0.0, 0.0, 1.0]))),
            ("i8".into(), numtype::typed(NumClass::Int8, &Matrix::row_vec(vec![-128.0, 5.0, 127.0]))),
            ("u16".into(), numtype::typed(NumClass::UInt16, &Matrix::nd(&[1, 1, 2], vec![65535.0, 7.0]))),
            ("i64".into(), numtype::typed(NumClass::Int64, &Matrix::scalar(-9.0))),
            ("sg".into(), numtype::typed(NumClass::Single, &Matrix::row_vec(vec![0.1, 2.5]))),
        ];
        for mat in [true, false] {
            let (back, skipped) = round_trip(vars.clone(), mat);
            assert!(skipped.is_empty(), "{skipped:?}");
            assert_eq!(get(&back, "N"), &Value::Num(nd.clone()));
            assert!(matches!(get(&back, "L"), Value::Bool(m) if m.dims() == vec![1, 2, 2]));
            for name in ["i8", "u16", "i64", "sg"] {
                assert_eq!(get(&back, name), &vars.iter().find(|v| v.0 == name).unwrap().1, "{name} (mat: {mat})");
            }
        }
    }

    #[test]
    fn many_variables_and_skips() {
        let vars: Vec<(String, Value)> = (0..100).map(|k| (format!("v{k}"), Value::scalar(k as f64))).chain([("f".to_string(), Value::Func(Rc::new(numera_core::value::Function::Named("sin".into()))))]).collect();
        let (bytes, skipped) = write(&vars, true);
        assert_eq!(skipped.len(), 1);
        let (back, _) = read(&bytes).unwrap();
        assert_eq!(back.len(), 100);
        assert!(matches!(get(&back, "v42"), Value::Num(m) if m.data == vec![42.0]));
        // many strings: many references in #refs#
        let big = numera_core::strings::value(30, 1, (0..30).map(|k| format!("s{k}")).collect());
        let (back, _) = round_trip(vec![("big".into(), big)], true);
        assert!(matches!(get(&back, "big"), Value::Strs(s) if s.data[29] == "s29" && s.rows == 30));
    }

    #[test]
    fn chunks_are_placed() {
        // a 5×3 array (C order) in 2×2 chunks
        let d = [5u64, 3];
        let c = [2u64, 2];
        let mut out = vec![0u8; 15];
        for i0 in (0..5).step_by(2) {
            for i1 in (0..3).step_by(2) {
                let mut chunk = vec![0u8; 4];
                for a in 0..2 {
                    for b in 0..2 {
                        chunk[a * 2 + b] = ((i0 + a) * 3 + i1 + b) as u8;
                    }
                }
                place(&mut out, &chunk, &d, &c, &[i0 as u64, i1 as u64], 1);
            }
        }
        assert_eq!(out, (0..15).collect::<Vec<u8>>());
    }

    /// A chunked dataset with the shuffle and deflate filters, as MATLAB writes larger
    /// arrays: a 3×5 double matrix (HDF5 dims [5, 3]) in 2×2 chunks, the last ones partial.
    #[test]
    fn chunked_and_compressed() {
        use flate2::write::ZlibEncoder;
        use std::io::Write;
        let (d0, d1) = (5u64, 3u64);
        let value = |i0: u64, i1: u64| (i0 * 10 + i1) as f64;
        let mut w = Writer { buf: vec![0; 96], leaf_k: 4, refs: Vec::new() };
        let mut chunks = Vec::new();
        for i0 in (0..d0).step_by(2) {
            for i1 in (0..d1).step_by(2) {
                let mut raw = Vec::new();
                for a in 0..2 {
                    for b in 0..2 {
                        raw.extend(value(i0 + a, i1 + b).to_le_bytes());
                    }
                }
                // shuffle: byte k of every element together
                let n = raw.len() / 8;
                let mut sh = vec![0u8; raw.len()];
                for e in 0..n {
                    for k in 0..8 {
                        sh[k * n + e] = raw[e * 8 + k];
                    }
                }
                let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                z.write_all(&sh).unwrap();
                let c = z.finish().unwrap();
                chunks.push((i0, i1, c.len() as u32, w.alloc(&c)));
            }
        }
        // B-tree v1, type 1 (chunks), one leaf: keys are size, mask and 3 offsets
        let mut t = b"TREE".to_vec();
        t.extend([1, 0]);
        t.extend((chunks.len() as u16).to_le_bytes());
        t.extend(UNDEF.to_le_bytes());
        t.extend(UNDEF.to_le_bytes());
        for (i0, i1, size, addr) in &chunks {
            t.extend(size.to_le_bytes());
            t.extend(0u32.to_le_bytes());
            for o in [*i0, *i1, 0] {
                t.extend(o.to_le_bytes());
            }
            t.extend(addr.to_le_bytes());
        }
        t.extend(0u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        for o in [d0, d1, 0] {
            t.extend(o.to_le_bytes());
        }
        let tree = w.alloc(&t);
        let mut layout = vec![3, 2, 3];
        layout.extend(tree.to_le_bytes());
        for c in [2u32, 2, 8] {
            layout.extend(c.to_le_bytes());
        }
        // filter pipeline v1: shuffle (2, element size 8), deflate (1, level 6)
        let mut pipe = vec![1, 2, 0, 0, 0, 0, 0, 0];
        for (id, cv) in [(2u16, 8u32), (1, 6)] {
            pipe.extend(id.to_le_bytes());
            pipe.extend(0u16.to_le_bytes());
            pipe.extend(1u16.to_le_bytes());
            pipe.extend(1u16.to_le_bytes());
            pipe.extend(cv.to_le_bytes());
            pipe.extend([0u8; 4]);
        }
        let ds = w.header(&[(0x01, dataspace_msg(&[d0, d1])), (0x03, dt_double()), (0x08, layout), (0x0B, pipe), (0x0C, class_attr("double"))]);
        let (root, tree, heap) = w.group(vec![("M".into(), ds)], &[]);
        let eof = w.buf.len() as u64;
        let mut sb = SIGNATURE.to_vec();
        sb.extend([0, 0, 0, 0, 0, 8, 8, 0, 4, 0, 16, 0, 0, 0, 0, 0]);
        for a in [0, UNDEF, eof, UNDEF, 0, root] {
            sb.extend(a.to_le_bytes());
        }
        sb.extend(1u32.to_le_bytes());
        sb.extend(0u32.to_le_bytes());
        sb.extend(tree.to_le_bytes());
        sb.extend(heap.to_le_bytes());
        w.buf[..96].copy_from_slice(&sb);
        let (vars, skipped) = read(&w.buf).unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
        let Value::Num(m) = get(&vars, "M") else { panic!() };
        assert_eq!((m.rows, m.cols), (3, 5));
        for r in 0..3 {
            for c in 0..5 {
                assert_eq!(m.get(r, c), value(c as u64, r as u64), "({r}, {c})");
            }
        }
    }

    /// A MATLAB sparse matrix: a group with data, ir, jc and the row count, read dense.
    #[test]
    fn sparse_is_made_dense() {
        // [0 2; 1 0; 0 3]: column 0 has row 1 (1), column 1 rows 0 (2) and 2 (3)
        let col = |v: Vec<f64>| Node::Data { dims: vec![v.len() as u64], t: dt_double(), data: doubles(&v), attrs: vec![] };
        let sp = Node::Group {
            members: vec![("data".into(), col(vec![1.0, 2.0, 3.0])), ("ir".into(), col(vec![1.0, 0.0, 2.0])), ("jc".into(), col(vec![0.0, 1.0, 3.0]))],
            attrs: vec![class_attr("double"), attr("MATLAB_sparse", dt_uint(8, false), &[], 3u64.to_le_bytes().to_vec())],
        };
        let mut w = Writer { buf: vec![0; 96], leaf_k: 4, refs: Vec::new() };
        let a = w.write(&sp);
        let mut rd = Reader::new(H5 { d: &w.buf, base: 0, so: 8, sl: 8 });
        let Read_::Val(Value::Num(m)) = rd.object(a).unwrap() else { panic!() };
        assert_eq!((m.rows, m.cols), (3, 2));
        assert_eq!(m.data, vec![0.0, 1.0, 0.0, 2.0, 0.0, 3.0]);
    }

    #[test]
    fn posix_like_names() {
        assert_eq!(ref_name(0), "a");
        assert_eq!(ref_name(25), "z");
        assert_eq!(ref_name(26), "ba");
    }

    /// A v7.3 file written by MATLAB 7.4, from scipy's test data, where scipy is installed.
    #[test]
    fn reads_matlab_file() {
        let candidates = std::process::Command::new("python3")
            .args(["-c", "import scipy.io.matlab, os; print(os.path.join(os.path.dirname(scipy.io.matlab.__file__), 'tests', 'data', 'testhdf5_7.4_GLNX86.mat'))"])
            .output();
        let Ok(out) = candidates else { return };
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let Ok(bytes) = std::fs::read(&path) else { return };
        let (vars, skipped) = read(&bytes).unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
        let Value::Num(m) = get(&vars, "testdouble") else { panic!("{vars:?}") };
        assert_eq!((m.rows, m.cols), (1, 9));
        for (k, x) in m.data.iter().enumerate() {
            assert!((x - std::f64::consts::FRAC_PI_4 * k as f64).abs() < 1e-12);
        }
    }
}
