//! Reads a Unity "serialized file": a table of objects plus, for each kind of object, a
//! description of its fields (the type tree). Objects are read by following that description,
//! so nothing about the game's own classes is built in.
//!
//! Supports the layout Unity has used since 2020 (format 22 and later, little-endian, with
//! type trees). Anything else is reported as an error, never guessed at.

/// One line of a type tree: a field, its type and how deep it is nested.
#[derive(Debug, Clone)]
pub struct TypeNode {
    pub level: u8,
    pub ty: String,
    pub name: String,
    pub meta: u32,
}

#[derive(Debug, Clone)]
pub struct TypeInfo {
    pub class_id: i32,
    pub nodes: Vec<TypeNode>,
}

#[derive(Debug, Clone, Copy)]
pub struct ObjectInfo {
    pub path_id: i64,
    pub start: usize,
    pub size: usize,
    pub type_index: usize,
}

pub struct SerializedFile<'a> {
    data: &'a [u8],
    pub types: Vec<TypeInfo>,
    pub objects: Vec<ObjectInfo>,
    /// Other files this one points into, in order; a pointer's file number N means `externals[N - 1]`.
    pub externals: Vec<String>,
}

/// A value read from an object.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Value>),
    Pair(Box<(Value, Value)>),
    Fields(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Fields(f) => f.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn int(&self) -> Option<i64> {
        match self {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn float(&self) -> Option<f64> {
        match self {
            Value::Float(v) => Some(*v),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(v) => Some(v),
            _ => None,
        }
    }
    pub fn list(&self) -> Option<&[Value]> {
        match self {
            Value::List(v) => Some(v),
            _ => None,
        }
    }
}

const COMMON_STRINGS: &str = include_str!("common_strings.txt");

/// Unity keeps the most used field and type names in a fixed table and refers to them by
/// position, counting each name plus one separator byte.
fn common_string(offset: usize) -> Option<&'static str> {
    let mut at = 0;
    for s in COMMON_STRINGS.lines() {
        if at == offset {
            return Some(s);
        }
        at += s.len() + 1;
    }
    None
}

struct Cur<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("asset file is damaged")?;
        let s = self.data.get(self.pos..end).ok_or("asset file is cut short")?;
        self.pos = end;
        Ok(s)
    }
    fn align(&mut self) {
        self.pos = self.pos.div_ceil(4) * 4;
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, each_at_least: usize) -> Result<usize, String> {
        let n = self.i32()?;
        if n < 0 || (n as usize).saturating_mul(each_at_least.max(1)) > self.data.len() - self.pos.min(self.data.len()) {
            return Err("asset file is damaged".into());
        }
        Ok(n as usize)
    }
    fn cstr(&mut self) -> Result<String, String> {
        let rest = self.data.get(self.pos..).ok_or("asset file is cut short")?;
        let end = rest.iter().position(|&b| b == 0).ok_or("asset file is cut short")?;
        self.pos += end + 1;
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}

fn be32(d: &[u8], at: usize) -> Result<u32, String> {
    Ok(u32::from_be_bytes(d.get(at..at + 4).ok_or("asset file is cut short")?.try_into().unwrap()))
}
fn be64(d: &[u8], at: usize) -> Result<u64, String> {
    Ok(u64::from_be_bytes(d.get(at..at + 8).ok_or("asset file is cut short")?.try_into().unwrap()))
}

impl<'a> SerializedFile<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, String> {
        let version = be32(data, 8)?;
        if version < 22 {
            return Err(format!("asset file format {version} is older than this reader supports"));
        }
        if *data.get(16).ok_or("asset file is cut short")? != 0 {
            return Err("big-endian asset files are not supported".into());
        }
        let data_offset = be64(data, 32)? as usize;
        let mut c = Cur { data, pos: 48 };
        c.cstr()?; // Unity version
        c.i32()?; // platform
        if c.u8()? == 0 {
            return Err("asset file has no type trees".into());
        }

        let type_count = c.count(23)?;
        let mut types = Vec::with_capacity(type_count);
        for _ in 0..type_count {
            let class_id = c.i32()?;
            c.u8()?; // stripped
            c.i16()?; // script index
            if class_id == 114 {
                c.take(16)?; // script id
            }
            c.take(16)?; // type hash
            let node_count = c.count(32)?;
            let strings_len = c.count(1)?;
            let raw = c.take(node_count * 32)?;
            let strings = c.take(strings_len)?;
            let name_at = |offset: u32| -> Result<String, String> {
                if offset & 0x8000_0000 != 0 {
                    return Ok(common_string((offset & 0x7fff_ffff) as usize).unwrap_or("?").to_string());
                }
                let rest = strings.get(offset as usize..).ok_or("asset file is damaged")?;
                let end = rest.iter().position(|&b| b == 0).ok_or("asset file is damaged")?;
                Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
            };
            let mut nodes = Vec::with_capacity(node_count);
            for n in raw.as_chunks::<32>().0 {
                let u = |at: usize| u32::from_le_bytes(n[at..at + 4].try_into().unwrap());
                nodes.push(TypeNode { level: n[2], ty: name_at(u(4))?, name: name_at(u(8))?, meta: u(20) });
            }
            let deps = c.count(4)?;
            c.take(deps * 4)?;
            types.push(TypeInfo { class_id, nodes });
        }

        let object_count = c.count(24)?;
        let mut objects = Vec::with_capacity(object_count);
        for _ in 0..object_count {
            c.align();
            let path_id = c.i64()?;
            let start = c.i64()?;
            let size = c.u32()? as usize;
            let type_index = c.i32()?;
            let start = usize::try_from(start).ok().and_then(|s| s.checked_add(data_offset)).ok_or("asset file is damaged")?;
            if type_index < 0 || type_index as usize >= types.len() || start.checked_add(size).is_none_or(|e| e > data.len()) {
                return Err("asset file is damaged".into());
            }
            objects.push(ObjectInfo { path_id, start, size, type_index: type_index as usize });
        }

        let script_count = c.count(12)?;
        for _ in 0..script_count {
            c.i32()?;
            c.align();
            c.i64()?;
        }
        let external_count = c.count(22)?;
        let mut externals = Vec::with_capacity(external_count);
        for _ in 0..external_count {
            c.cstr()?;
            c.take(16)?;
            c.i32()?;
            externals.push(c.cstr()?);
        }
        Ok(Self { data, types, objects, externals })
    }

    pub fn class_id(&self, o: &ObjectInfo) -> i32 {
        self.types[o.type_index].class_id
    }

    /// Reads an object's top-level fields in order and stops after the one named `last`
    /// (or at the end, or at a kind of field this reader does not know). The fields read
    /// so far are returned either way, so callers ask only for what they need.
    pub fn read(&self, o: &ObjectInfo, last: &str) -> Result<Value, String> {
        let nodes = &self.types[o.type_index].nodes;
        let mut c = Cur { data: &self.data[o.start..o.start + o.size], pos: 0 };
        let mut fields = Vec::new();
        let mut i = 1;
        while i < nodes.len() {
            if nodes[i].ty == "ManagedReferencesRegistry" {
                break;
            }
            let (value, next) = read_node(nodes, i, &mut c, 0)?;
            let name = nodes[i].name.clone();
            let done = name == last;
            fields.push((name, value));
            if done {
                break;
            }
            i = next;
        }
        Ok(Value::Fields(fields))
    }
}

/// Index of the first node after `i` and everything nested in it.
fn after(nodes: &[TypeNode], i: usize) -> usize {
    let level = nodes[i].level;
    let mut j = i + 1;
    while j < nodes.len() && nodes[j].level > level {
        j += 1;
    }
    j
}

const ALIGN: u32 = 0x4000;

fn read_node(nodes: &[TypeNode], i: usize, c: &mut Cur, depth: u32) -> Result<(Value, usize), String> {
    if depth > 64 {
        return Err("asset data is nested too deeply".into());
    }
    let node = &nodes[i];
    let end = after(nodes, i);
    let mut align = node.meta & ALIGN != 0;
    let value = match node.ty.as_str() {
        "bool" | "UInt8" | "char" => Value::Int(c.u8()? as i64),
        "SInt8" => Value::Int(c.u8()? as i8 as i64),
        "short" | "SInt16" => Value::Int(c.i16()? as i64),
        "UInt16" | "unsigned short" => Value::Int(c.i16()? as u16 as i64),
        "int" | "SInt32" => Value::Int(c.i32()? as i64),
        "UInt32" | "unsigned int" | "Type*" => Value::Int(c.u32()? as i64),
        "long long" | "SInt64" | "UInt64" | "unsigned long long" | "FileSize" => Value::Int(c.i64()?),
        "float" => Value::Float(f32::from_le_bytes(c.take(4)?.try_into().unwrap()) as f64),
        "double" => Value::Float(f64::from_le_bytes(c.take(8)?.try_into().unwrap())),
        "string" => {
            let n = c.count(1)?;
            let s = String::from_utf8_lossy(c.take(n)?).into_owned();
            align = true;
            Value::Str(s)
        }
        "TypelessData" => {
            let n = c.count(1)?;
            Value::Bytes(c.take(n)?.to_vec())
        }
        "pair" => {
            let (first, next) = read_node(nodes, i + 1, c, depth + 1)?;
            let (second, _) = read_node(nodes, next, c, depth + 1)?;
            Value::Pair(Box::new((first, second)))
        }
        "ManagedReferencesRegistry" | "ReferencedObject" => return Err("asset uses managed references, which are not supported here".into()),
        _ if i + 1 < end && nodes[i + 1].ty == "Array" => {
            // A list: a count, then that many elements described by the Array's second child.
            align |= nodes[i + 1].meta & ALIGN != 0;
            let element = i + 3;
            if element >= end {
                return Err("asset file is damaged".into());
            }
            let n = c.count(1)?;
            if matches!(nodes[element].ty.as_str(), "UInt8" | "char" | "SInt8") {
                Value::Bytes(c.take(n)?.to_vec())
            } else {
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(read_node(nodes, element, c, depth + 1)?.0);
                }
                Value::List(items)
            }
        }
        _ => {
            let mut fields = Vec::new();
            let mut j = i + 1;
            while j < end {
                let (v, next) = read_node(nodes, j, c, depth + 1)?;
                fields.push((nodes[j].name.clone(), v));
                j = next;
            }
            Value::Fields(fields)
        }
    };
    if align {
        c.align();
    }
    Ok((value, end))
}
