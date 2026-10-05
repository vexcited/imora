// onnx tensors: element types, their bytes wherever they live, and the fp32 to fp16 narrowing.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use anyhow::{Context, anyhow, bail};

use crate::proto::onnx::{StringStringEntryProto, TensorProto, tensor_proto::DataLocation};

pub const FLOAT: i32 = 1;
pub const UINT8: i32 = 2;
pub const INT8: i32 = 3;
pub const UINT16: i32 = 4;
pub const INT16: i32 = 5;
pub const INT32: i32 = 6;
pub const INT64: i32 = 7;
pub const BOOL: i32 = 9;
pub const FLOAT16: i32 = 10;
pub const DOUBLE: i32 = 11;
pub const UINT32: i32 = 12;
pub const UINT64: i32 = 13;
pub const BFLOAT16: i32 = 16;

/// bytes per element, none for the types that are not plain arrays.
pub fn item_size(dtype: i32) -> Option<usize> {
    Some(match dtype {
        UINT8 | INT8 | BOOL => 1,
        UINT16 | INT16 | FLOAT16 | BFLOAT16 => 2,
        FLOAT | INT32 | UINT32 => 4,
        INT64 | DOUBLE | UINT64 => 8,
        _ => return None,
    })
}

pub fn element_count(tensor: &TensorProto) -> usize {
    tensor.dims.iter().map(|d| (*d).max(0) as usize).product()
}

/// where an external tensor's bytes are, relative to the model's folder.
pub struct External {
    pub location: String,
    pub offset: u64,
    pub length: Option<u64>,
}

pub fn external(tensor: &TensorProto) -> Option<External> {
    if tensor.data_location.map(|l| l.enum_value_or_default()) != Some(DataLocation::EXTERNAL) {
        return None;
    }
    let entry = |key: &str| tensor.external_data.iter().find(|e| e.key() == key).map(|e| e.value().to_string());
    Some(External {
        location: entry("location")?,
        offset: entry("offset").and_then(|v| v.parse().ok()).unwrap_or(0),
        length: entry("length").and_then(|v| v.parse().ok()),
    })
}

/// the tensor's little endian bytes, read from its sidecar when it is external.
pub fn bytes(tensor: &TensorProto, base: &Path) -> anyhow::Result<Vec<u8>> {
    let dtype = tensor.data_type();
    let size = item_size(dtype).ok_or_else(|| anyhow!("tensor {} has unsupported type {dtype}", tensor.name()))?;
    let wanted = element_count(tensor) * size;
    if let Some(found) = external(tensor) {
        let path = base.join(&found.location);
        let length = found.length.unwrap_or(wanted as u64);
        let mut file = File::open(&path).with_context(|| format!("opening {}", path.display()))?;
        file.seek(SeekFrom::Start(found.offset))?;
        let mut out = vec![0u8; length as usize];
        file.read_exact(&mut out).with_context(|| format!("reading {} from {}", tensor.name(), path.display()))?;
        return Ok(out);
    }
    if let Some(raw) = &tensor.raw_data {
        return Ok(raw.clone());
    }
    let mut out = Vec::with_capacity(wanted);
    match dtype {
        FLOAT => tensor.float_data.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes())),
        DOUBLE => tensor.double_data.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes())),
        INT64 => tensor.int64_data.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes())),
        UINT32 | UINT64 => tensor.uint64_data.iter().for_each(|v| {
            out.extend_from_slice(&v.to_le_bytes()[..size]);
        }),
        // the narrow types sit one per int32, fp16 as its bits.
        _ => tensor.int32_data.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()[..size])),
    }
    if out.len() != wanted {
        bail!("tensor {} holds {} bytes, not {wanted}", tensor.name(), out.len());
    }
    Ok(out)
}

/// replaces the tensor's contents with inline raw bytes.
pub fn set_raw(tensor: &mut TensorProto, dtype: i32, raw: Vec<u8>) {
    tensor.data_type = Some(dtype);
    tensor.float_data.clear();
    tensor.int32_data.clear();
    tensor.int64_data.clear();
    tensor.double_data.clear();
    tensor.uint64_data.clear();
    tensor.string_data.clear();
    tensor.external_data.clear();
    tensor.data_location = None;
    tensor.raw_data = Some(raw);
}

pub fn set_external(tensor: &mut TensorProto, location: &str, offset: u64, length: u64) {
    let raw = tensor.raw_data.take();
    debug_assert!(raw.is_none() || raw.as_ref().is_some_and(Vec::is_empty) || length > 0);
    tensor.float_data.clear();
    tensor.int32_data.clear();
    tensor.int64_data.clear();
    tensor.double_data.clear();
    tensor.uint64_data.clear();
    let entry = |key: &str, value: String| {
        let mut e = StringStringEntryProto::new();
        e.key = Some(key.into());
        e.value = Some(value);
        e
    };
    tensor.external_data = vec![
        entry("location", location.into()),
        entry("offset", offset.to_string()),
        entry("length", length.to_string()),
    ];
    tensor.data_location = Some(DataLocation::EXTERNAL.into());
}

pub fn tensor(name: &str, dtype: i32, dims: &[i64], raw: Vec<u8>) -> TensorProto {
    let mut t = TensorProto::new();
    t.name = (!name.is_empty()).then(|| name.to_string());
    t.dims = dims.to_vec();
    set_raw(&mut t, dtype, raw);
    t
}

pub fn from_i64(name: &str, dims: &[i64], values: &[i64]) -> TensorProto {
    tensor(name, INT64, dims, values.iter().flat_map(|v| v.to_le_bytes()).collect())
}

pub fn from_f32(name: &str, dims: &[i64], values: &[f32]) -> TensorProto {
    tensor(name, FLOAT, dims, values.iter().flat_map(|v| v.to_le_bytes()).collect())
}

/// a float scalar or array of the given float type, as `np.array(value, dtype)`.
pub fn from_float(name: &str, dtype: i32, dims: &[i64], values: &[f64]) -> TensorProto {
    match dtype {
        FLOAT16 => tensor(
            name,
            FLOAT16,
            dims,
            values.iter().flat_map(|v| half::f16::from_f64(*v).to_bits().to_le_bytes()).collect(),
        ),
        DOUBLE => tensor(name, DOUBLE, dims, values.iter().flat_map(|v| v.to_le_bytes()).collect()),
        _ => tensor(name, FLOAT, dims, values.iter().flat_map(|v| (*v as f32).to_le_bytes()).collect()),
    }
}

/// a constant read into numbers, for the checks rewrites make.
#[derive(Clone, Debug)]
pub struct Values {
    pub dtype: i32,
    pub dims: Vec<i64>,
    pub raw: Vec<u8>,
}

impl Values {
    pub fn len(&self) -> usize {
        self.dims.iter().map(|d| (*d).max(0) as usize).product()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// the values as integers, none for float types.
    pub fn ints(&self) -> Option<Vec<i64>> {
        let size = item_size(self.dtype)?;
        let chunks = self.raw.chunks_exact(size);
        Some(match self.dtype {
            INT64 => chunks.map(|c| i64::from_le_bytes(c.try_into().unwrap())).collect(),
            INT32 => chunks.map(|c| i32::from_le_bytes(c.try_into().unwrap()) as i64).collect(),
            INT16 => chunks.map(|c| i16::from_le_bytes(c.try_into().unwrap()) as i64).collect(),
            INT8 => chunks.map(|c| c[0] as i8 as i64).collect(),
            UINT8 | BOOL => chunks.map(|c| c[0] as i64).collect(),
            UINT16 => chunks.map(|c| u16::from_le_bytes(c.try_into().unwrap()) as i64).collect(),
            UINT32 => chunks.map(|c| u32::from_le_bytes(c.try_into().unwrap()) as i64).collect(),
            UINT64 => chunks.map(|c| u64::from_le_bytes(c.try_into().unwrap()) as i64).collect(),
            _ => return None,
        })
    }

    /// the values widened to f64, none for types that are not numbers.
    pub fn floats(&self) -> Option<Vec<f64>> {
        let size = item_size(self.dtype)?;
        let chunks = self.raw.chunks_exact(size);
        Some(match self.dtype {
            FLOAT => chunks.map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
            FLOAT16 => {
                chunks.map(|c| half::f16::from_bits(u16::from_le_bytes(c.try_into().unwrap())).to_f64()).collect()
            }
            BFLOAT16 => {
                chunks.map(|c| half::bf16::from_bits(u16::from_le_bytes(c.try_into().unwrap())).to_f64()).collect()
            }
            DOUBLE => chunks.map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect(),
            _ => self.ints()?.into_iter().map(|v| v as f64).collect(),
        })
    }

    /// `not np.any(values)`.
    pub fn all_zero(&self) -> bool {
        match self.dtype {
            FLOAT | FLOAT16 | BFLOAT16 | DOUBLE => self.floats().is_some_and(|v| v.iter().all(|x| *x == 0.0)),
            _ => self.raw.iter().all(|b| *b == 0),
        }
    }
}

/// what fp16 can represent, exclusively: values are clamped rather than rounded to zero or to infinity.
const SMALLEST_SUBNORMAL: f32 = 5.96e-08;
const LARGEST_FINITE: f32 = 65504.0;

/// `narrow`: fp32 to fp16, preserving sign and finiteness. nan, the zeros and the infinities pass through.
pub fn narrow(value: f32) -> half::f16 {
    let magnitude = value.abs();
    let clamped = if magnitude > 0.0 && magnitude < SMALLEST_SUBNORMAL {
        SMALLEST_SUBNORMAL.copysign(value)
    } else if value.is_finite() && magnitude > LARGEST_FINITE {
        LARGEST_FINITE.copysign(value)
    } else {
        value
    };
    half::f16::from_f32(clamped)
}

/// fp32 bytes narrowed to fp16 bytes.
pub fn narrow_bytes(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() / 2);
    for chunk in raw.as_chunks::<4>().0 {
        out.extend_from_slice(&narrow(f32::from_le_bytes(*chunk)).to_bits().to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_clamps_like_upstream() {
        assert_eq!(narrow(1e-9).to_bits(), 1);
        assert_eq!(narrow(-1e-9).to_bits(), 0x8001);
        assert_eq!(narrow(1e6).to_f32(), 65504.0);
        assert_eq!(narrow(-1e6).to_f32(), -65504.0);
        assert!(narrow(f32::INFINITY).is_infinite());
        assert!(narrow(f32::NAN).is_nan());
        assert_eq!(narrow(0.0).to_bits(), 0);
        assert_eq!(narrow(-0.0).to_bits(), 0x8000);
        // ties go to even, like numpy's astype.
        assert_eq!(narrow(1.0 + 1.0 / 2048.0).to_f32(), 1.0);
    }
}
