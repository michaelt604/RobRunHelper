//! Reads a Unity asset bundle (the `UnityFS` container): a list of compressed blocks that
//! together hold a few named files. Only what Rob Run's bundles use is supported: LZ4 or
//! uncompressed blocks. Any part of a file can be read without unpacking the rest.

use std::io::{Read, Seek, SeekFrom};

/// One file inside the bundle.
#[derive(Debug, Clone)]
pub struct Node {
    /// Where it starts in the unpacked data.
    pub offset: u64,
    pub size: u64,
    pub name: String,
}

struct Block {
    unpacked: u32,
    packed: u32,
    flags: u16,
    /// Where the packed bytes are in the bundle file.
    file_offset: u64,
    /// Where the unpacked bytes sit in the unpacked data.
    data_offset: u64,
}

pub struct Bundle<R> {
    reader: R,
    blocks: Vec<Block>,
    pub nodes: Vec<Node>,
    /// The block unpacked last; neighbouring reads usually hit it again.
    cached: Option<(usize, Vec<u8>)>,
}

/// No block or header in a real bundle comes near this; anything larger is a damaged file.
const MAX_PIECE: u32 = 64 << 20;

fn unpack(kind: u32, packed: &[u8], unpacked_len: usize) -> Result<Vec<u8>, String> {
    match kind {
        0 => Ok(packed.to_vec()),
        2 | 3 => lz4_flex::block::decompress(packed, unpacked_len).map_err(|e| format!("bundle block is damaged: {e}")),
        other => Err(format!("bundle uses compression type {other}, which is not supported")),
    }
}

struct Bytes<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bytes<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.data.get(self.pos..self.pos + n).ok_or("bundle header is cut short")?;
        self.pos += n;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn cstr(&mut self) -> Result<String, String> {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let end = rest.iter().position(|&b| b == 0).ok_or("bundle header is cut short")?;
        let s = String::from_utf8_lossy(&rest[..end]).into_owned();
        self.pos += end + 1;
        Ok(s)
    }
}

impl<R: Read + Seek> Bundle<R> {
    pub fn open(mut reader: R) -> Result<Self, String> {
        let io = |e: std::io::Error| format!("cannot read bundle: {e}");
        let mut head = vec![0u8; 256];
        reader.seek(SeekFrom::Start(0)).map_err(io)?;
        let got = read_up_to(&mut reader, &mut head).map_err(io)?;
        head.truncate(got);
        let mut h = Bytes { data: &head, pos: 0 };
        if h.cstr()? != "UnityFS" {
            return Err("not a Unity bundle".into());
        }
        let version = h.u32()?;
        h.cstr()?;
        h.cstr()?;
        let file_size = h.u64()?;
        let (info_packed, info_unpacked, flags) = (h.u32()?, h.u32()?, h.u32()?);
        if info_packed > MAX_PIECE || info_unpacked > MAX_PIECE {
            return Err("bundle header is damaged".into());
        }
        let mut pos = h.pos as u64;
        if version >= 7 {
            pos = pos.div_ceil(16) * 16;
        }
        let info_at_end = flags & 0x80 != 0;
        let info_pos = if info_at_end { file_size.checked_sub(info_packed as u64).ok_or("bundle header is damaged")? } else { pos };
        let mut packed = vec![0u8; info_packed as usize];
        reader.seek(SeekFrom::Start(info_pos)).map_err(io)?;
        reader.read_exact(&mut packed).map_err(io)?;
        let info = unpack(flags & 0x3f, &packed, info_unpacked as usize)?;
        let mut data_start = if info_at_end { pos } else { pos + info_packed as u64 };
        if flags & 0x200 != 0 {
            data_start = data_start.div_ceil(16) * 16;
        }

        let mut b = Bytes { data: &info, pos: 16 };
        let count = b.u32()? as usize;
        if count > info.len() / 10 {
            return Err("bundle header is damaged".into());
        }
        let mut blocks = Vec::with_capacity(count);
        let (mut file_offset, mut data_offset) = (data_start, 0u64);
        for _ in 0..count {
            let (unpacked, packed, flags) = (b.u32()?, b.u32()?, b.u16()?);
            if unpacked > MAX_PIECE || packed > MAX_PIECE {
                return Err("bundle header is damaged".into());
            }
            blocks.push(Block { unpacked, packed, flags, file_offset, data_offset });
            file_offset += packed as u64;
            data_offset += unpacked as u64;
        }
        let count = b.u32()? as usize;
        if count > info.len() / 21 {
            return Err("bundle header is damaged".into());
        }
        let mut nodes = Vec::with_capacity(count);
        for _ in 0..count {
            let (offset, size, _flags) = (b.u64()?, b.u64()?, b.u32()?);
            nodes.push(Node { offset, size, name: b.cstr()? });
        }
        Ok(Self { reader, blocks, nodes, cached: None })
    }

    fn block(&mut self, index: usize) -> Result<&[u8], String> {
        if self.cached.as_ref().map(|c| c.0) != Some(index) {
            let b = &self.blocks[index];
            let mut packed = vec![0u8; b.packed as usize];
            let io = |e: std::io::Error| format!("cannot read bundle: {e}");
            self.reader.seek(SeekFrom::Start(b.file_offset)).map_err(io)?;
            self.reader.read_exact(&mut packed).map_err(io)?;
            let data = unpack((b.flags & 0x3f) as u32, &packed, b.unpacked as usize)?;
            if data.len() != b.unpacked as usize {
                return Err("bundle block is damaged".into());
            }
            self.cached = Some((index, data));
        }
        Ok(&self.cached.as_ref().unwrap().1)
    }

    /// Reads `len` bytes of the unpacked data starting at `offset`.
    pub fn read(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        let total = self.blocks.last().map_or(0, |b| b.data_offset + b.unpacked as u64);
        if offset.checked_add(len as u64).is_none_or(|end| end > total) {
            return Err("read past the end of the bundle".into());
        }
        let mut out = Vec::with_capacity(len);
        let mut index = self.blocks.partition_point(|b| b.data_offset + b.unpacked as u64 <= offset);
        let mut at = offset;
        while out.len() < len {
            let start = (at - self.blocks[index].data_offset) as usize;
            let data = self.block(index)?;
            let n = (data.len() - start).min(len - out.len());
            out.extend_from_slice(&data[start..start + n]);
            at += n as u64;
            index += 1;
        }
        Ok(out)
    }

    /// Reads a whole file from the bundle. Meant for the small ones; `limit` guards against surprises.
    pub fn read_node(&mut self, index: usize, limit: u64) -> Result<Vec<u8>, String> {
        let node = self.nodes.get(index).ok_or("bundle has fewer files than expected")?.clone();
        if node.size > limit {
            return Err(format!("{} is larger than expected ({} bytes)", node.name, node.size));
        }
        self.read(node.offset, node.size as usize)
    }
}

fn read_up_to<R: Read>(r: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match r.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}
