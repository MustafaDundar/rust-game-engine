//! GLB unpacking, URI decoding, and glTF buffer/accessor/primitive decoding.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};

use super::json::JsonValue;
use crate::{Color, Material3DId, MeshSurface};

const GLB_MAGIC: [u8; 4] = *b"glTF";
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

/// Cap on element count for accessors without a `bufferView` (all zeros) so a
/// tiny JSON file cannot request a huge allocation.
const MAX_BUFFERLESS_COUNT: usize = 1 << 20;

/// Extracted slices of a `.glb` container.
pub(crate) struct Glb<'a> {
    pub json: &'a [u8],
    pub bin: Option<&'a [u8]>,
}

/// Whether `bytes` begin with the `.glb` magic header.
pub(crate) fn is_glb(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[..4] == GLB_MAGIC
}

/// Parses a `.glb` container (version 2 only). Unknown chunk types are skipped.
pub(crate) fn parse_glb(bytes: &[u8]) -> Result<Glb<'_>, String> {
    if bytes.len() < 12 {
        return Err("GLB header is truncated".into());
    }
    if bytes[..4] != GLB_MAGIC {
        return Err("invalid GLB magic".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != GLB_VERSION {
        return Err(format!("unsupported GLB version {version}, expected 2"));
    }
    let declared_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if declared_len < 12 || declared_len > bytes.len() {
        return Err(format!(
            "GLB declared length {declared_len} is out of bounds for {} bytes",
            bytes.len()
        ));
    }

    let mut offset = 12usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: Option<&[u8]> = None;
    let mut chunk_index = 0usize;

    while offset < declared_len {
        let header_end = offset
            .checked_add(8)
            .filter(|&e| e <= declared_len)
            .ok_or_else(|| format!("truncated GLB chunk header at byte {offset}"))?;
        let chunk_len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let chunk_type = u32::from_le_bytes(bytes[offset + 4..header_end].try_into().unwrap());
        let data_end = header_end
            .checked_add(chunk_len)
            .filter(|&e| e <= declared_len)
            .ok_or_else(|| {
                format!("GLB chunk length {chunk_len} at byte {offset} exceeds file length")
            })?;
        let data = &bytes[header_end..data_end];
        if chunk_index == 0 {
            if chunk_type != CHUNK_JSON {
                return Err("first GLB chunk must be JSON".into());
            }
            json_chunk = Some(data);
        } else if chunk_type == CHUNK_BIN && bin_chunk.is_none() {
            bin_chunk = Some(data);
        }
        // Unknown chunks (and any duplicate chunks) are skipped.
        offset = data_end;
        chunk_index += 1;
    }

    let json = json_chunk.ok_or_else(|| "GLB file has no JSON chunk".to_string())?;
    Ok(Glb {
        json,
        bin: bin_chunk,
    })
}

/// Classification of a glTF URI string.
pub(crate) enum UriKind {
    Data(Vec<u8>),
    Path(String),
}

/// Classifies a URI into either a decoded base64 data URI or a percent-decoded
/// relative/file path. Refuses other URI schemes such as `http:`.
pub(crate) fn parse_uri(uri: &str) -> Result<UriKind, String> {
    if uri
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        return decode_data_uri(&uri[5..]).map(UriKind::Data);
    }
    if let Some(scheme) = uri_scheme(uri) {
        return Err(format!("unsupported URI scheme '{scheme}' in '{uri}'"));
    }
    percent_decode(uri).map(UriKind::Path)
}

/// Returns the percent-decoded relative path of `uri`, or `None` for a `data:`
/// URI without decoding its base64 payload. Refuses other URI schemes.
pub(crate) fn uri_relative_path(uri: &str) -> Result<Option<String>, String> {
    if uri
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        return Ok(None);
    }
    if let Some(scheme) = uri_scheme(uri) {
        return Err(format!("unsupported URI scheme '{scheme}' in '{uri}'"));
    }
    percent_decode(uri).map(Some)
}

/// Returns the RFC 3986 scheme of `uri` if one is present.
pub(crate) fn uri_scheme(uri: &str) -> Option<&str> {
    let bytes = uri.as_bytes();
    let colon = bytes.iter().position(|&b| b == b':')?;
    if colon == 0 {
        return None;
    }
    let prefix = &bytes[..colon];
    if !prefix[0].is_ascii_alphabetic() {
        return None;
    }
    if prefix[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        Some(&uri[..colon])
    } else {
        None
    }
}

/// Decodes a `data:[<mediatype>];base64,<payload>` URI (after the `data:` prefix).
pub(crate) fn decode_data_uri(rest: &str) -> Result<Vec<u8>, String> {
    let Some(comma) = rest.find(',') else {
        return Err("data URI is missing ','".into());
    };
    let meta = &rest[..comma];
    let payload = &rest[comma + 1..];
    let is_base64 = meta
        .split(';')
        .next_back()
        .is_some_and(|part| part.trim().eq_ignore_ascii_case("base64"));
    if !is_base64 {
        return Err("only base64 data URIs are supported".into());
    }
    decode_base64(payload)
}

/// Decodes standard base64 (ignoring ASCII whitespace).
pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity((input.len() / 4).saturating_mul(3));
    let mut buf = [0u8; 4];
    let mut n = 0usize;
    let mut pad = 0usize;
    let mut finished = false;

    for &b in input.as_bytes() {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            continue;
        }
        if finished {
            return Err("unexpected data after base64 padding".into());
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                if pad > 2 || n < 2 {
                    return Err("invalid base64 padding".into());
                }
                0
            }
            _ => return Err(format!("invalid base64 byte 0x{b:02x}")),
        };
        if pad > 0 && b != b'=' {
            return Err("invalid base64 byte after padding".into());
        }
        buf[n] = val;
        n += 1;
        if n == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            if pad < 2 {
                out.push((buf[1] << 4) | (buf[2] >> 2));
            }
            if pad == 0 {
                out.push((buf[2] << 6) | buf[3]);
            }
            if pad > 0 {
                finished = true;
            }
            n = 0;
        }
    }
    if n != 0 {
        return Err("truncated base64 data".into());
    }
    Ok(out)
}

/// Percent-decodes `%XX` escapes into UTF-8.
pub(crate) fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(format!("incomplete percent-escape in URI '{input}'"));
            }
            let hi = hex_val(bytes[i + 1])
                .ok_or_else(|| format!("invalid percent-escape in URI '{input}'"))?;
            let lo = hex_val(bytes[i + 2])
                .ok_or_else(|| format!("invalid percent-escape in URI '{input}'"))?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| format!("URI '{input}' is not valid UTF-8 after decoding"))
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Linear channel value to sRGB (inverse of `Color::to_linear`).
pub(crate) fn linear_to_srgb(c: f32) -> f32 {
    if !c.is_finite() || c <= 0.0 {
        0.0
    } else if c == 1.0 {
        1.0
    } else if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

pub(crate) fn linear_rgba_to_color(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color::rgba(
        linear_to_srgb(r),
        linear_to_srgb(g),
        linear_to_srgb(b),
        if a.is_finite() { a } else { 1.0 },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ComponentType {
    I8,
    U8,
    I16,
    U16,
    U32,
    F32,
}

impl ComponentType {
    fn from_code(code: u32) -> Result<Self, String> {
        match code {
            5120 => Ok(Self::I8),
            5121 => Ok(Self::U8),
            5122 => Ok(Self::I16),
            5123 => Ok(Self::U16),
            5125 => Ok(Self::U32),
            5126 => Ok(Self::F32),
            _ => Err(format!("unknown accessor componentType {code}")),
        }
    }

    fn byte_size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::U32 | Self::F32 => 4,
        }
    }

    fn read_f32(self, bytes: &[u8], normalized: bool) -> f32 {
        match (self, normalized) {
            (Self::I8, false) => (bytes[0] as i8) as f32,
            (Self::I8, true) => ((bytes[0] as i8) as f32 / 127.0).max(-1.0),
            (Self::U8, false) => bytes[0] as f32,
            (Self::U8, true) => bytes[0] as f32 / 255.0,
            (Self::I16, false) => i16::from_le_bytes([bytes[0], bytes[1]]) as f32,
            (Self::I16, true) => {
                (i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32767.0).max(-1.0)
            }
            (Self::U16, false) => u16::from_le_bytes([bytes[0], bytes[1]]) as f32,
            (Self::U16, true) => u16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 65535.0,
            (Self::U32, false) => {
                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f32
            }
            (Self::U32, true) => {
                (u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64
                    / u32::MAX as f64) as f32
            }
            (Self::F32, _) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        }
    }

    fn read_u32_index(self, bytes: &[u8]) -> Result<u32, String> {
        match self {
            Self::U8 => Ok(u32::from(bytes[0])),
            Self::U16 => Ok(u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))),
            Self::U32 => Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
            _ => Err(format!("invalid index componentType {self:?}")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AccessorType {
    Scalar,
    Vec2,
    Vec3,
    Vec4,
    Mat2,
    Mat3,
    Mat4,
}

impl AccessorType {
    fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "SCALAR" => Ok(Self::Scalar),
            "VEC2" => Ok(Self::Vec2),
            "VEC3" => Ok(Self::Vec3),
            "VEC4" => Ok(Self::Vec4),
            "MAT2" => Ok(Self::Mat2),
            "MAT3" => Ok(Self::Mat3),
            "MAT4" => Ok(Self::Mat4),
            _ => Err(format!("unknown accessor type '{name}'")),
        }
    }

    fn components(self) -> usize {
        match self {
            Self::Scalar => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 | Self::Mat2 => 4,
            Self::Mat3 => 9,
            Self::Mat4 => 16,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct BufferView {
    pub buffer: usize,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub byte_stride: Option<usize>,
}

impl BufferView {
    pub fn parse(obj: &BTreeMap<String, JsonValue>, buffer_lens: &[usize]) -> Result<Self, String> {
        let buffer = obj
            .get("buffer")
            .and_then(JsonValue::as_usize)
            .ok_or("bufferView is missing integer 'buffer'")?;
        let buf_len = *buffer_lens
            .get(buffer)
            .ok_or_else(|| format!("bufferView references unknown buffer {buffer}"))?;
        let byte_offset = match obj.get("byteOffset") {
            Some(v) => v.as_usize().ok_or("invalid bufferView 'byteOffset'")?,
            None => 0,
        };
        let byte_length = obj
            .get("byteLength")
            .and_then(JsonValue::as_usize)
            .ok_or("bufferView is missing integer 'byteLength'")?;
        let byte_stride = match obj.get("byteStride") {
            Some(v) => {
                let s = v.as_usize().ok_or("invalid bufferView 'byteStride'")?;
                if s == 0 {
                    return Err("bufferView 'byteStride' must be positive".into());
                }
                Some(s)
            }
            None => None,
        };
        let end = byte_offset
            .checked_add(byte_length)
            .ok_or("bufferView byteOffset + byteLength overflow")?;
        if end > buf_len {
            return Err(format!(
                "bufferView range {byte_offset}..{end} exceeds buffer {buffer} length {buf_len}"
            ));
        }
        Ok(Self {
            buffer,
            byte_offset,
            byte_length,
            byte_stride,
        })
    }

    pub fn slice<'a>(&self, buffers: &'a [Vec<u8>]) -> &'a [u8] {
        &buffers[self.buffer][self.byte_offset..self.byte_offset + self.byte_length]
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SparseAccessor {
    pub count: usize,
    pub indices_view: usize,
    pub indices_offset: usize,
    pub indices_type: ComponentType,
    pub values_view: usize,
    pub values_offset: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Accessor {
    pub buffer_view: Option<usize>,
    pub byte_offset: usize,
    pub component_type: ComponentType,
    pub normalized: bool,
    pub count: usize,
    pub kind: AccessorType,
    pub sparse: Option<SparseAccessor>,
}

impl Accessor {
    pub fn parse(obj: &BTreeMap<String, JsonValue>, views: &[BufferView]) -> Result<Self, String> {
        let buffer_view = match obj.get("bufferView") {
            Some(v) => {
                let idx = v.as_usize().ok_or("invalid accessor 'bufferView'")?;
                if idx >= views.len() {
                    return Err(format!("accessor references unknown bufferView {idx}"));
                }
                Some(idx)
            }
            None => None,
        };
        let byte_offset = match obj.get("byteOffset") {
            Some(v) => v.as_usize().ok_or("invalid accessor 'byteOffset'")?,
            None => 0,
        };
        let component_code = obj
            .get("componentType")
            .and_then(JsonValue::as_u32)
            .ok_or("accessor is missing 'componentType'")?;
        let component_type = ComponentType::from_code(component_code)?;
        let normalized = match obj.get("normalized") {
            Some(v) => v.as_bool().ok_or("invalid accessor 'normalized'")?,
            None => false,
        };
        let count = obj
            .get("count")
            .and_then(JsonValue::as_usize)
            .ok_or("accessor is missing integer 'count'")?;
        let kind_name = obj
            .get("type")
            .and_then(JsonValue::as_str)
            .ok_or("accessor is missing 'type'")?;
        let kind = AccessorType::from_name(kind_name)?;

        let elem_size = kind
            .components()
            .checked_mul(component_type.byte_size())
            .ok_or("accessor element size overflow")?;

        if let Some(bv_idx) = buffer_view {
            let bv = &views[bv_idx];
            let stride = bv.byte_stride.unwrap_or(elem_size);
            if stride < elem_size {
                return Err(format!(
                    "bufferView byteStride {stride} is smaller than element size {elem_size}"
                ));
            }
            check_strided_range(byte_offset, count, stride, elem_size, bv.byte_length)?;
        }

        let sparse = match obj.get("sparse") {
            Some(v) => {
                let s_obj = v.as_object().ok_or("accessor 'sparse' must be an object")?;
                let s_count = s_obj
                    .get("count")
                    .and_then(JsonValue::as_usize)
                    .ok_or("sparse accessor is missing integer 'count'")?;
                if s_count > count {
                    return Err(format!(
                        "sparse count {s_count} exceeds accessor count {count}"
                    ));
                }
                let ind = s_obj
                    .get("indices")
                    .and_then(JsonValue::as_object)
                    .ok_or("sparse accessor is missing 'indices'")?;
                let indices_view = ind
                    .get("bufferView")
                    .and_then(JsonValue::as_usize)
                    .ok_or("sparse indices missing 'bufferView'")?;
                let indices_bv = views
                    .get(indices_view)
                    .ok_or_else(|| format!("sparse indices unknown bufferView {indices_view}"))?;
                let indices_offset = match ind.get("byteOffset") {
                    Some(x) => x.as_usize().ok_or("invalid sparse indices 'byteOffset'")?,
                    None => 0,
                };
                let ind_code = ind
                    .get("componentType")
                    .and_then(JsonValue::as_u32)
                    .ok_or("sparse indices missing 'componentType'")?;
                let indices_type = ComponentType::from_code(ind_code)?;
                if !matches!(
                    indices_type,
                    ComponentType::U8 | ComponentType::U16 | ComponentType::U32
                ) {
                    return Err(format!("invalid sparse indices componentType {ind_code}"));
                }
                let ind_size = indices_type.byte_size();
                check_strided_range(
                    indices_offset,
                    s_count,
                    ind_size,
                    ind_size,
                    indices_bv.byte_length,
                )?;

                let vals = s_obj
                    .get("values")
                    .and_then(JsonValue::as_object)
                    .ok_or("sparse accessor is missing 'values'")?;
                let values_view = vals
                    .get("bufferView")
                    .and_then(JsonValue::as_usize)
                    .ok_or("sparse values missing 'bufferView'")?;
                let values_bv = views
                    .get(values_view)
                    .ok_or_else(|| format!("sparse values unknown bufferView {values_view}"))?;
                let values_offset = match vals.get("byteOffset") {
                    Some(x) => x.as_usize().ok_or("invalid sparse values 'byteOffset'")?,
                    None => 0,
                };
                check_strided_range(
                    values_offset,
                    s_count,
                    elem_size,
                    elem_size,
                    values_bv.byte_length,
                )?;

                Some(SparseAccessor {
                    count: s_count,
                    indices_view,
                    indices_offset,
                    indices_type,
                    values_view,
                    values_offset,
                })
            }
            None => None,
        };

        Ok(Self {
            buffer_view,
            byte_offset,
            component_type,
            normalized,
            count,
            kind,
            sparse,
        })
    }

    fn read_floats(&self, views: &[BufferView], buffers: &[Vec<u8>]) -> Result<Vec<f32>, String> {
        let comps = self.kind.components();
        let comp_size = self.component_type.byte_size();
        let elem_size = comps * comp_size;

        if self.buffer_view.is_none() && self.count > MAX_BUFFERLESS_COUNT {
            return Err(format!(
                "bufferless accessor count {} exceeds limit {MAX_BUFFERLESS_COUNT}",
                self.count
            ));
        }
        let total = self
            .count
            .checked_mul(comps)
            .ok_or("accessor float count overflow")?;

        let mut out = if let Some(bv_idx) = self.buffer_view {
            let bv = &views[bv_idx];
            let slice = bv.slice(buffers);
            let stride = bv.byte_stride.unwrap_or(elem_size);
            let mut out = Vec::with_capacity(total);
            for i in 0..self.count {
                let base = self.byte_offset + i * stride;
                for c in 0..comps {
                    let pos = base + c * comp_size;
                    out.push(
                        self.component_type
                            .read_f32(&slice[pos..pos + comp_size], self.normalized),
                    );
                }
            }
            out
        } else {
            vec![0.0; total]
        };

        if let Some(sparse) = &self.sparse {
            let ind_slice = views[sparse.indices_view].slice(buffers);
            let val_slice = views[sparse.values_view].slice(buffers);
            let ind_size = sparse.indices_type.byte_size();
            for k in 0..sparse.count {
                let ind_pos = sparse.indices_offset + k * ind_size;
                let target = sparse
                    .indices_type
                    .read_u32_index(&ind_slice[ind_pos..ind_pos + ind_size])?
                    as usize;
                if target >= self.count {
                    return Err(format!(
                        "sparse index {target} out of range for accessor count {}",
                        self.count
                    ));
                }
                let val_base = sparse.values_offset + k * elem_size;
                let dst = target * comps;
                for c in 0..comps {
                    let pos = val_base + c * comp_size;
                    out[dst + c] = self
                        .component_type
                        .read_f32(&val_slice[pos..pos + comp_size], self.normalized);
                }
            }
        }
        Ok(out)
    }

    fn read_indices(&self, views: &[BufferView], buffers: &[Vec<u8>]) -> Result<Vec<u32>, String> {
        if self.kind != AccessorType::Scalar {
            return Err(format!(
                "indices accessor must be SCALAR, got {:?}",
                self.kind
            ));
        }
        if self.normalized {
            return Err("indices accessor must not be normalized".into());
        }
        if !matches!(
            self.component_type,
            ComponentType::U8 | ComponentType::U16 | ComponentType::U32
        ) {
            return Err(format!(
                "indices accessor has unsupported componentType {:?}",
                self.component_type
            ));
        }
        if self.buffer_view.is_none() && self.count > MAX_BUFFERLESS_COUNT {
            return Err(format!(
                "bufferless indices accessor count {} exceeds limit {MAX_BUFFERLESS_COUNT}",
                self.count
            ));
        }
        let comp_size = self.component_type.byte_size();
        let mut out = if let Some(bv_idx) = self.buffer_view {
            let bv = &views[bv_idx];
            let slice = bv.slice(buffers);
            let stride = bv.byte_stride.unwrap_or(comp_size);
            let mut out = Vec::with_capacity(self.count);
            for i in 0..self.count {
                let pos = self.byte_offset + i * stride;
                out.push(
                    self.component_type
                        .read_u32_index(&slice[pos..pos + comp_size])?,
                );
            }
            out
        } else {
            vec![0u32; self.count]
        };

        if let Some(sparse) = &self.sparse {
            let ind_slice = views[sparse.indices_view].slice(buffers);
            let val_slice = views[sparse.values_view].slice(buffers);
            let ind_size = sparse.indices_type.byte_size();
            for k in 0..sparse.count {
                let ind_pos = sparse.indices_offset + k * ind_size;
                let target = sparse
                    .indices_type
                    .read_u32_index(&ind_slice[ind_pos..ind_pos + ind_size])?
                    as usize;
                if target >= self.count {
                    return Err(format!(
                        "sparse index {target} out of range for indices count {}",
                        self.count
                    ));
                }
                let val_pos = sparse.values_offset + k * comp_size;
                out[target] = self
                    .component_type
                    .read_u32_index(&val_slice[val_pos..val_pos + comp_size])?;
            }
        }
        Ok(out)
    }
}

fn check_strided_range(
    byte_offset: usize,
    count: usize,
    stride: usize,
    elem_size: usize,
    view_len: usize,
) -> Result<(), String> {
    if count == 0 {
        if byte_offset > view_len {
            return Err(format!(
                "accessor byteOffset {byte_offset} exceeds bufferView length {view_len}"
            ));
        }
        return Ok(());
    }
    let last_offset = (count - 1)
        .checked_mul(stride)
        .ok_or("accessor stride calculation overflow")?;
    let span = last_offset
        .checked_add(elem_size)
        .ok_or("accessor byte span overflow")?;
    let end = byte_offset
        .checked_add(span)
        .ok_or("accessor byte end overflow")?;
    if end > view_len {
        return Err(format!(
            "accessor range {byte_offset}..{end} exceeds bufferView length {view_len}"
        ));
    }
    Ok(())
}

/// A decoded primitive ready to turn into a `MeshSurface` once materials get IDs.
#[derive(Clone, Debug)]
pub(crate) struct DecodedSurface {
    pub surface: MeshSurface,
    /// `Some(i)` refers to glTF `materials[i]`, `None` to the glTF default material.
    pub material_index: Option<usize>,
    pub has_vertex_colors: bool,
}

/// Outcome of decoding a single mesh primitive.
pub(crate) enum DecodedPrimitive {
    Surface(DecodedSurface),
    /// Point or line primitive (skipped).
    NonTriangle,
    /// Primitive without a `POSITION` attribute (skipped per glTF 2.0).
    MissingPosition,
    /// Triangle primitive with zero whole triangles.
    Empty,
}

/// Estimates the vertices + indices budget cost of a primitive from accessor
/// counts before allocating or decoding any buffers.
pub(crate) fn primitive_budget_cost(
    prim: &BTreeMap<String, JsonValue>,
    accessors: &[Accessor],
) -> Result<usize, String> {
    let mode = match prim.get("mode") {
        Some(v) => v.as_u32().ok_or("invalid primitive 'mode'")?,
        None => 4,
    };
    match mode {
        0..=3 => return Ok(0),
        4..=6 => {}
        _ => return Err(format!("unknown primitive mode {mode}")),
    }

    let attrs = prim
        .get("attributes")
        .and_then(JsonValue::as_object)
        .ok_or("primitive is missing 'attributes'")?;

    let Some(pos_val) = attrs.get("POSITION") else {
        return Ok(0);
    };
    let pos_idx = pos_val
        .as_usize()
        .ok_or("invalid POSITION accessor index")?;
    let pos_acc = accessors
        .get(pos_idx)
        .ok_or_else(|| format!("POSITION references unknown accessor {pos_idx}"))?;
    let vertex_count = pos_acc.count;
    let has_normals = attrs.contains_key("NORMAL");

    let raw_index_count = match prim.get("indices") {
        Some(v) => {
            let idx = v.as_usize().ok_or("invalid primitive 'indices'")?;
            accessors
                .get(idx)
                .ok_or_else(|| format!("indices references unknown accessor {idx}"))?
                .count
        }
        None => vertex_count,
    };

    let corner_count = match mode {
        4 => (raw_index_count / 3)
            .checked_mul(3)
            .ok_or("triangle index count overflow")?,
        5 | 6 => raw_index_count
            .saturating_sub(2)
            .checked_mul(3)
            .ok_or("triangle strip/fan index count overflow")?,
        _ => unreachable!(),
    };

    let vertices = if has_normals {
        vertex_count
    } else {
        corner_count.max(vertex_count)
    };
    let indices = corner_count.max(raw_index_count);
    vertices
        .checked_add(indices)
        .ok_or_else(|| "primitive vertex/index count overflow".into())
}

/// Decodes one glTF mesh primitive into clockwise triangles.
pub(crate) fn decode_primitive(
    prim: &BTreeMap<String, JsonValue>,
    accessors: &[Accessor],
    views: &[BufferView],
    buffers: &[Vec<u8>],
    material_count: usize,
) -> Result<DecodedPrimitive, String> {
    let mode = match prim.get("mode") {
        Some(v) => v.as_u32().ok_or("invalid primitive 'mode'")?,
        None => 4, // TRIANGLES
    };
    match mode {
        0..=3 => return Ok(DecodedPrimitive::NonTriangle),
        4..=6 => {}
        _ => return Err(format!("unknown primitive mode {mode}")),
    }

    let material_index = match prim.get("material") {
        Some(v) => {
            let idx = v.as_usize().ok_or("invalid primitive 'material'")?;
            if idx >= material_count {
                return Err(format!("primitive references unknown material {idx}"));
            }
            Some(idx)
        }
        None => None,
    };

    let attrs = prim
        .get("attributes")
        .and_then(JsonValue::as_object)
        .ok_or("primitive is missing 'attributes'")?;

    let Some(pos_val) = attrs.get("POSITION") else {
        return Ok(DecodedPrimitive::MissingPosition);
    };
    let pos_idx = pos_val
        .as_usize()
        .ok_or("invalid POSITION accessor index")?;
    let pos_acc = accessors
        .get(pos_idx)
        .ok_or_else(|| format!("POSITION references unknown accessor {pos_idx}"))?;
    if pos_acc.kind != AccessorType::Vec3 {
        return Err(format!(
            "POSITION accessor must be VEC3, got {:?}",
            pos_acc.kind
        ));
    }
    let pos_floats = pos_acc.read_floats(views, buffers)?;
    let vertex_count = pos_acc.count;
    let mut vertices = Vec::with_capacity(vertex_count);
    for chunk in pos_floats.as_chunks::<3>().0 {
        let v = Vec3::new(chunk[0], chunk[1], chunk[2]);
        if !v.is_finite() {
            return Err("POSITION contains non-finite value".into());
        }
        vertices.push(v);
    }

    let normals = match attrs.get("NORMAL") {
        Some(v) => {
            let idx = v.as_usize().ok_or("invalid NORMAL accessor index")?;
            let acc = accessors
                .get(idx)
                .ok_or_else(|| format!("NORMAL references unknown accessor {idx}"))?;
            if acc.kind != AccessorType::Vec3 {
                return Err(format!("NORMAL accessor must be VEC3, got {:?}", acc.kind));
            }
            if acc.count != vertex_count {
                return Err(format!(
                    "NORMAL count {} does not match POSITION count {vertex_count}",
                    acc.count
                ));
            }
            let floats = acc.read_floats(views, buffers)?;
            let mut out = Vec::with_capacity(vertex_count);
            for chunk in floats.as_chunks::<3>().0 {
                let n = Vec3::new(chunk[0], chunk[1], chunk[2]);
                out.push(if n.is_finite() {
                    n.normalize_or(Vec3::Y)
                } else {
                    Vec3::Y
                });
            }
            out
        }
        None => Vec::new(),
    };

    let uvs = match attrs.get("TEXCOORD_0") {
        Some(v) => {
            let idx = v.as_usize().ok_or("invalid TEXCOORD_0 accessor index")?;
            let acc = accessors
                .get(idx)
                .ok_or_else(|| format!("TEXCOORD_0 references unknown accessor {idx}"))?;
            if acc.kind != AccessorType::Vec2 {
                return Err(format!(
                    "TEXCOORD_0 accessor must be VEC2, got {:?}",
                    acc.kind
                ));
            }
            if acc.count != vertex_count {
                return Err(format!(
                    "TEXCOORD_0 count {} does not match POSITION count {vertex_count}",
                    acc.count
                ));
            }
            let floats = acc.read_floats(views, buffers)?;
            let mut out = Vec::with_capacity(vertex_count);
            for chunk in floats.as_chunks::<2>().0 {
                let u = if chunk[0].is_finite() { chunk[0] } else { 0.0 };
                let v = if chunk[1].is_finite() { chunk[1] } else { 0.0 };
                out.push(Vec2::new(u, v));
            }
            out
        }
        None => Vec::new(),
    };

    let colors = match attrs.get("COLOR_0") {
        Some(v) => {
            let idx = v.as_usize().ok_or("invalid COLOR_0 accessor index")?;
            let acc = accessors
                .get(idx)
                .ok_or_else(|| format!("COLOR_0 references unknown accessor {idx}"))?;
            if !matches!(acc.kind, AccessorType::Vec3 | AccessorType::Vec4) {
                return Err(format!(
                    "COLOR_0 accessor must be VEC3 or VEC4, got {:?}",
                    acc.kind
                ));
            }
            if acc.count != vertex_count {
                return Err(format!(
                    "COLOR_0 count {} does not match POSITION count {vertex_count}",
                    acc.count
                ));
            }
            let floats = acc.read_floats(views, buffers)?;
            let mut out = Vec::with_capacity(vertex_count);
            match acc.kind {
                AccessorType::Vec3 => {
                    for chunk in floats.as_chunks::<3>().0 {
                        out.push(linear_rgba_to_color(chunk[0], chunk[1], chunk[2], 1.0));
                    }
                }
                AccessorType::Vec4 => {
                    for chunk in floats.as_chunks::<4>().0 {
                        out.push(linear_rgba_to_color(chunk[0], chunk[1], chunk[2], chunk[3]));
                    }
                }
                _ => unreachable!(),
            }
            out
        }
        None => Vec::new(),
    };

    let raw_indices: Vec<u32> = match prim.get("indices") {
        Some(v) => {
            let idx = v.as_usize().ok_or("invalid primitive 'indices'")?;
            let acc = accessors
                .get(idx)
                .ok_or_else(|| format!("indices references unknown accessor {idx}"))?;
            let raw = acc.read_indices(views, buffers)?;
            for &i in &raw {
                if (i as usize) >= vertex_count {
                    return Err(format!(
                        "primitive index {i} out of bounds for {vertex_count} vertices"
                    ));
                }
            }
            raw
        }
        None => {
            let vc = u32::try_from(vertex_count)
                .map_err(|_| format!("vertex count {vertex_count} exceeds u32::MAX"))?;
            (0..vc).collect()
        }
    };

    // Convert glTF counter-clockwise topology to RGE clockwise triangles.
    let cw_indices = triangulate_cw(mode, &raw_indices)?;
    if cw_indices.is_empty() {
        return Ok(DecodedPrimitive::Empty);
    }

    let has_vertex_colors = !colors.is_empty();
    let surface = if normals.is_empty() {
        // glTF 2.0 spec requires flat normals when NORMAL is omitted.
        unweld_with_flat_normals(&vertices, &uvs, &colors, &cw_indices)
    } else {
        MeshSurface {
            vertices,
            normals,
            uvs,
            colors,
            indices: cw_indices,
            material: Material3DId::NONE,
        }
    };

    Ok(DecodedPrimitive::Surface(DecodedSurface {
        surface,
        material_index,
        has_vertex_colors,
    }))
}

/// Builds clockwise triangle index triples from glTF CCW mode 4/5/6 indices.
fn triangulate_cw(mode: u32, raw: &[u32]) -> Result<Vec<u32>, String> {
    match mode {
        4 => {
            // TRIANGLES: (a, b, c) CCW -> (a, c, b) CW.
            let tri_count = raw.len() / 3;
            let len = tri_count.checked_mul(3).ok_or("triangle index overflow")?;
            let mut out = Vec::with_capacity(len);
            for tri in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[tri[0], tri[2], tri[1]]);
            }
            Ok(out)
        }
        5 => {
            // TRIANGLE_STRIP:
            // even k: CCW (k, k+1, k+2) -> CW (k, k+2, k+1)
            // odd  k: CCW (k+1, k, k+2) -> CW (k, k+1, k+2)
            let tri_count = raw.len().saturating_sub(2);
            let len = tri_count.checked_mul(3).ok_or("triangle strip overflow")?;
            let mut out = Vec::with_capacity(len);
            for k in 0..tri_count {
                let (a, b, c) = if k % 2 == 0 {
                    (raw[k], raw[k + 2], raw[k + 1])
                } else {
                    (raw[k], raw[k + 1], raw[k + 2])
                };
                if a != b && b != c && a != c {
                    out.extend_from_slice(&[a, b, c]);
                }
            }
            Ok(out)
        }
        6 => {
            // TRIANGLE_FAN: CCW (0, k, k+1) -> CW (0, k+1, k).
            let tri_count = raw.len().saturating_sub(2);
            let len = tri_count.checked_mul(3).ok_or("triangle fan overflow")?;
            let mut out = Vec::with_capacity(len);
            for k in 1..=tri_count {
                out.extend_from_slice(&[raw[0], raw[k + 1], raw[k]]);
            }
            Ok(out)
        }
        _ => unreachable!(),
    }
}

/// Duplicates vertices per triangle so each face gets a flat normal.
fn unweld_with_flat_normals(
    positions: &[Vec3],
    uvs: &[Vec2],
    colors: &[Color],
    cw_indices: &[u32],
) -> MeshSurface {
    let n = cw_indices.len();
    let mut out_pos = Vec::with_capacity(n);
    let mut out_nrm = Vec::with_capacity(n);
    let mut out_uv = if uvs.is_empty() {
        Vec::new()
    } else {
        Vec::with_capacity(n)
    };
    let mut out_col = if colors.is_empty() {
        Vec::new()
    } else {
        Vec::with_capacity(n)
    };

    for tri in cw_indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (p0, p1, p2) = (positions[i0], positions[i1], positions[i2]);
        // Same clockwise normal convention as `MeshSurface::generate_normals`.
        let normal = (p2 - p0).cross(p1 - p0).normalize_or(Vec3::Y);
        out_pos.extend_from_slice(&[p0, p1, p2]);
        out_nrm.extend_from_slice(&[normal, normal, normal]);
        if !uvs.is_empty() {
            out_uv.extend_from_slice(&[uvs[i0], uvs[i1], uvs[i2]]);
        }
        if !colors.is_empty() {
            out_col.extend_from_slice(&[colors[i0], colors[i1], colors[i2]]);
        }
    }

    MeshSurface {
        vertices: out_pos,
        normals: out_nrm,
        uvs: out_uv,
        colors: out_col,
        indices: Vec::new(),
        material: Material3DId::NONE,
    }
}
