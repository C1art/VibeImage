//! Makes networks with 8-bit weights work on every processor.
//!
//! Without VNNI instructions, sums of two products of 8-bit numbers are kept in 16 bits, where
//! they overflow if the weights use all 8 bits. The results are useless then. This turns every
//! convolution into two, whose weights add up to the original ones and are small enough. That is
//! exact, unlike rounding the weights, which this kind of network doesn't survive.

use std::{collections::HashMap, ops::Range};

use crate::{CutoutError, model::unusable};

/// Fields of the ONNX file format, which consists of protocol buffers.
mod field {
    pub const MODEL_GRAPH: u64 = 7;
    pub const GRAPH_NODE: u64 = 1;
    pub const GRAPH_TENSOR: u64 = 5;
    pub const NODE_INPUT: u64 = 1;
    pub const NODE_OUTPUT: u64 = 2;
    pub const NODE_NAME: u64 = 3;
    pub const NODE_OPERATION: u64 = 4;
    pub const TENSOR_TYPE: u64 = 2;
    pub const TENSOR_INTEGERS: u64 = 5;
    pub const TENSOR_NAME: u64 = 8;
    pub const TENSOR_BYTES: u64 = 9;
}

const TYPE_U8: u64 = 2;

/// Networks without convolutions of 8-bit numbers stay as they are.
pub fn split_weights(file: Vec<u8>) -> Result<Vec<u8>, CutoutError> {
    try_split(file).ok_or_else(|| unusable("its weights can't be read"))
}

fn try_split(mut file: Vec<u8>) -> Option<Vec<u8>> {
    let whole = fields(&file, 0..file.len())?;
    let Some(graph) = whole.iter().find(|field| field.id == field::MODEL_GRAPH) else {
        return Some(file);
    };
    let (graph, graph_field) = (graph.bytes()?, graph.all.clone());
    let parts = fields(&file, graph.clone())?;
    let mut tensors = HashMap::new();
    for part in parts.iter().filter(|part| part.id == field::GRAPH_TENSOR) {
        let tensor = fields(&file, part.bytes()?)?;
        let name = tensor.iter().find(|field| field.id == field::TENSOR_NAME)?;
        tensors.insert(file[name.bytes()?].to_vec(), tensor);
    }

    let mut added = Vec::new();
    let mut changes = Vec::new();
    for part in parts.iter().filter(|part| part.id == field::GRAPH_NODE) {
        let node = fields(&file, part.bytes()?)?;
        let all = |id| node.iter().filter(move |field| field.id == id);
        let operation = all(field::NODE_OPERATION).next()?.bytes()?;
        if file[operation] != *b"ConvInteger" {
            continue;
        }
        let inputs = all(field::NODE_INPUT)
            .map(Field::bytes)
            .collect::<Option<Vec<_>>>()?;
        let [input, weights, input_zero, zero] = inputs.try_into().ok()?;
        let output = all(field::NODE_OUTPUT).next()?.bytes()?;
        let halves = Halves::new(
            &file,
            tensors.get(&file[weights.clone()])?,
            tensors.get(&file[zero.clone()])?,
        )?;

        let name = |suffix: &str| [&file[output.clone()], suffix.as_bytes()].concat();
        let (second, second_zero) = (name("/second_weights"), name("/second_zero"));
        let second_output = name("/second");
        // Just as long as the old name, so it can be replaced where it is.
        let mut first_output = file[output.clone()].to_vec();
        *first_output.first_mut()? = b'/';

        let mut copy = Vec::new();
        for input in [&file[input], &second, &file[input_zero], &second_zero] {
            append(&mut copy, field::NODE_INPUT, input);
        }
        append(&mut copy, field::NODE_OUTPUT, &second_output);
        for field in &node {
            let is_new = [field::NODE_INPUT, field::NODE_OUTPUT, field::NODE_NAME];
            if !is_new.contains(&field.id) {
                copy.extend_from_slice(&file[field.all.clone()]);
            }
        }
        append(&mut added, field::GRAPH_NODE, &copy);

        let mut sum = Vec::new();
        append(&mut sum, field::NODE_INPUT, &first_output);
        append(&mut sum, field::NODE_INPUT, &second_output);
        append(&mut sum, field::NODE_OUTPUT, &file[output.clone()]);
        append(&mut sum, field::NODE_OPERATION, b"Add");
        append(&mut added, field::GRAPH_NODE, &sum);

        halves.append_second(&file, &second, &second_zero, &mut added);
        changes.push((output, first_output));
        changes.push((halves.weights, halves.first));
        changes.push((halves.zero, halves.first_zero));
    }
    if added.is_empty() {
        return Some(file);
    }
    for (range, new) in changes {
        file.get_mut(range)
            .filter(|old| old.len() == new.len())?
            .copy_from_slice(&new);
    }

    let mut result = Vec::with_capacity(file.len() + added.len() + 10);
    result.extend_from_slice(&file[..graph_field.start]);
    append_key(&mut result, field::MODEL_GRAPH);
    append_number(&mut result, graph.len() + added.len());
    result.extend_from_slice(&file[graph]);
    result.extend_from_slice(&added);
    result.extend_from_slice(&file[graph_field.end..]);
    Some(result)
}

/// Weights as two sets that add up to them.
struct Halves<'a> {
    weights_tensor: &'a [Field],
    zero_tensor: &'a [Field],
    /// Where the original weights and their zero point are.
    weights: Range<usize>,
    zero: Range<usize>,
    first: Vec<u8>,
    second: Vec<u8>,
    first_zero: Vec<u8>,
    second_zero: Vec<u8>,
}

impl<'a> Halves<'a> {
    fn new(file: &[u8], weights_tensor: &'a [Field], zero_tensor: &'a [Field]) -> Option<Self> {
        let find = |tensor: &[Field], id| {
            let mut fields = tensor.iter();
            fields.find(|field| field.id == id).map(Field::content)
        };
        let is_u8 = |tensor| {
            matches!(
                find(tensor, field::TENSOR_TYPE),
                Some(Content::Number(TYPE_U8))
            )
        };
        if !is_u8(weights_tensor) || !is_u8(zero_tensor) {
            return None;
        }
        let Content::Bytes(weights) = find(weights_tensor, field::TENSOR_BYTES)? else {
            return None;
        };
        let Content::Bytes(zero) = find(zero_tensor, field::TENSOR_INTEGERS)? else {
            return None;
        };
        let (value, length) = number(&file[zero.clone()])?;
        let value = i32::from(u8::try_from(value).ok()?);
        if length != zero.len() {
            return None;
        }

        // The results are 0 to 128. The engine multiplies them with numbers from -128 to 127, and
        // two such products just fit into 16 bits.
        let zeros = [value / 2, value - value / 2];
        let (first, second) = file[weights.clone()]
            .iter()
            .map(|&weight| {
                let weight = i32::from(weight) - value;
                let half = weight / 2;
                ((zeros[0] + half) as u8, (zeros[1] + weight - half) as u8)
            })
            .unzip();
        let encoded = |value: i32| {
            let mut bytes = Vec::new();
            append_number(&mut bytes, value as usize);
            bytes
        };
        // As long as the old one, so it can be replaced where it is.
        let mut first_zero = encoded(zeros[0]);
        while first_zero.len() < zero.len() {
            *first_zero.last_mut()? |= 0x80;
            first_zero.push(0);
        }
        Some(Self {
            weights_tensor,
            zero_tensor,
            weights,
            zero,
            first,
            second,
            first_zero,
            second_zero: encoded(zeros[1]),
        })
    }

    fn append_second(&self, file: &[u8], name: &[u8], zero_name: &[u8], target: &mut Vec<u8>) {
        let mut append_like = |old: &[Field], name: &[u8], id, values: &[u8]| {
            let mut tensor = Vec::with_capacity(values.len() + 64);
            for field in old {
                if field.id != id && field.id != field::TENSOR_NAME {
                    tensor.extend_from_slice(&file[field.all.clone()]);
                }
            }
            append(&mut tensor, field::TENSOR_NAME, name);
            append(&mut tensor, id, values);
            append(target, field::GRAPH_TENSOR, &tensor);
        };
        append_like(self.weights_tensor, name, field::TENSOR_BYTES, &self.second);
        append_like(
            self.zero_tensor,
            zero_name,
            field::TENSOR_INTEGERS,
            &self.second_zero,
        );
    }
}

struct Field {
    id: u64,
    /// Together with its number and length.
    all: Range<usize>,
    content: Content,
}

#[derive(Clone)]
enum Content {
    Number(u64),
    Bytes(Range<usize>),
}

impl Field {
    fn content(&self) -> Content {
        self.content.clone()
    }

    fn bytes(&self) -> Option<Range<usize>> {
        match &self.content {
            Content::Bytes(range) => Some(range.clone()),
            Content::Number(_) => None,
        }
    }
}

fn fields(file: &[u8], message: Range<usize>) -> Option<Vec<Field>> {
    let (mut at, end) = (message.start, message.end);
    let mut result = Vec::new();
    while at < end {
        let start = at;
        let mut next_number = || {
            let (value, length) = number(&file[at..end])?;
            at += length;
            Some(value)
        };
        let key = next_number()?;
        let length = match key & 7 {
            0 => None,
            1 => Some(8),
            2 => Some(usize::try_from(next_number()?).ok()?),
            5 => Some(4),
            _ => return None,
        };
        let content = match length {
            None => Content::Number(next_number()?),
            Some(length) => {
                let start = at;
                at = start.checked_add(length).filter(|at| *at <= end)?;
                Content::Bytes(start..at)
            }
        };
        result.push(Field {
            id: key >> 3,
            all: start..at,
            content,
        });
    }
    Some(result)
}

/// Reads a number of variable length, and how many bytes it has.
fn number(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0;
    for (index, byte) in bytes.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

fn append_number(target: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        target.push(value as u8 | 0x80);
        value >>= 7;
    }
    target.push(value as u8);
}

fn append_key(target: &mut Vec<u8>, id: u64) {
    target.push((id << 3 | 2) as u8);
}

fn append(target: &mut Vec<u8>, id: u64, content: &[u8]) {
    append_key(target, id);
    append_number(target, content.len());
    target.extend_from_slice(content);
}

#[cfg(test)]
mod tests {
    use rten::{Value, op_registry};
    use rten_tensor::{NdTensor, prelude::*};

    use super::*;

    fn message(parts: &[(u64, &[u8])]) -> Vec<u8> {
        let mut result = Vec::new();
        for (id, content) in parts {
            append(&mut result, *id, content);
        }
        result
    }

    fn tensor(name: &str, sizes: &[u8], values: (u64, &[u8])) -> Vec<u8> {
        let mut tensor: Vec<u8> = sizes.iter().flat_map(|size| [1 << 3, *size]).collect();
        tensor.extend([2 << 3, TYPE_U8 as u8]);
        tensor.extend(message(&[values, (field::TENSOR_NAME, name.as_bytes())]));
        tensor
    }

    /// A list of the same number as an attribute of a node.
    fn list(name: &str, number: u8, count: usize) -> Vec<u8> {
        let numbers = [8 << 3, number].repeat(count);
        [&*message(&[(1, name.as_bytes())]), &numbers, &[160, 1, 7]].concat()
    }

    /// A convolution of all pairs of extreme values, which overflows unless something is done.
    fn network(weights: &[u8], zero: usize) -> Vec<u8> {
        let mut encoded_zero = Vec::new();
        append_number(&mut encoded_zero, zero);
        let node = message(&[
            (1, b"x"),
            (1, b"weights"),
            (1, b"x_zero"),
            (1, b"zero"),
            (2, b"sum"),
            (4, b"ConvInteger"),
            (5, &list("strides", 1, 2)),
            (5, &list("dilations", 1, 2)),
            (5, &list("pads", 0, 4)),
        ]);
        let count = weights.len() as u8;
        let graph = message(&[
            (1, &node),
            (5, &tensor("weights", &[1, count, 1, 1], (9, weights))),
            (5, &tensor("zero", &[], (5, &encoded_zero))),
            (5, &tensor("x_zero", &[], (5, &[0]))),
            (11, &message(&[(1, b"x")])),
            (12, &message(&[(1, b"sum")])),
        ]);
        // The version of the format, which networks need to have.
        let version = message(&[(8, &[2 << 3, 13])]);
        [&[1 << 3, 8], &*version, &message(&[(7, &graph)])].concat()
    }

    #[test]
    fn split_weights_give_exact_results() {
        for zero in [0, 1, 127, 128, 201, 255] {
            let weights: Vec<u8> = (0..32).map(|i| [255, 254, 0, 1, 128][i % 5]).collect();
            let file = split_weights(network(&weights, zero)).unwrap();
            let network = rten::ModelOptions::with_ops(op_registry!(Add, ConvInteger))
                .load(file)
                .unwrap();
            let inputs: Vec<u8> = (0..32).map(|i| [255, 255, 3][i % 3]).collect();
            let expected: i32 = weights
                .iter()
                .zip(&inputs)
                .map(|(weight, input)| (i32::from(*weight) - zero as i32) * i32::from(*input))
                .sum();
            let input = NdTensor::from_data([1, 32, 1, 1], inputs);
            let (source, target) = (network.input_ids()[0], network.output_ids()[0]);
            let output = network
                .run(vec![(source, Value::from(input).into())], &[target], None)
                .unwrap();
            let output: NdTensor<i32, 4> = output.into_iter().next().unwrap().try_into().unwrap();
            assert_eq!(output.to_vec(), [expected]);
        }
    }

    #[test]
    fn damaged_files_are_errors() {
        for file in [vec![0xff; 20], vec![7 << 3 | 2, 50, 1], vec![3]] {
            assert!(split_weights(file).is_err());
        }
        // Cut off or changed anywhere.
        let file = network(&[1, 2, 3], 200);
        for index in 0..file.len() {
            let _ = split_weights(file[..index].to_vec());
            let mut changed = file.clone();
            changed[index] = 0x7f;
            let _ = split_weights(changed);
        }
    }
}
