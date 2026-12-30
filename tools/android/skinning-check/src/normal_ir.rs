//! Tiny fail-closed CPU evaluator for the actual Naga normal- and joint-function IR.
//! Only the operations encountered here are admitted. No GPU or mirrored shader body.
use naga::{BinaryOperator as Op, Expression as E, MathFunction as Math, Statement as S};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    U(u32),
    UV(Vec<u32>),
    /// A place in the buffer of this binding of group 2, or in a local variable.
    Buffer(u32, Vec<usize>),
    Local(usize),
    F(f32),
    V(Vec<f32>),
    M(Vec<Vec<f32>>),
    B(bool),
    BV(Vec<bool>),
}
type Result<T> = std::result::Result<T, String>;
pub const DIVIDE_ZERO: &str = "division by zero in actual shader IR";
pub const NORMALIZE_ZERO: &str = "normalize zero in actual shader IR";

/// What the shader reads: `current_skin_index` of every mesh (binding 0), and the current and
/// the previous joint matrices (bindings 1 and 6).
#[derive(Default)]
pub struct Buffers {
    pub skin_index: u32,
    pub joints: Vec<[[f32; 4]; 4]>,
    pub previous_joints: Vec<[[f32; 4]; 4]>,
}
impl Buffers {
    fn load(&self, binding: u32, path: &[usize]) -> Result<Value> {
        // The joints are a bare array in the shader before, and the field of a struct since.
        let (joints, joint) = match (binding, path) {
            (0, [_, 0]) => return Ok(Value::U(self.skin_index)),
            (1, [joint] | [0, joint]) => (&self.joints, *joint),
            (6, [joint] | [0, joint]) => (&self.previous_joints, *joint),
            other => return Err(format!("unsupported buffer read: {other:?}")),
        };
        let joint = joints.get(joint).ok_or("read past the joints")?;
        Ok(Value::M(joint.map(Vec::from).into()))
    }
}
fn vector(value: Value) -> Result<Vec<f32>> {
    match value { Value::V(v) => Ok(v), _ => Err("vector required".into()) }
}
fn scalar(value: Value) -> Result<f32> {
    match value { Value::F(v) => Ok(v), _ => Err("scalar required".into()) }
}
fn binary(op: Op, left: Value, right: Value) -> Result<Value> {
    use Value::*;
    match (op, left, right) {
        (Op::Equal, F(a), F(b)) => Ok(B(a == b)),
        (Op::Add, U(a), U(b)) => Ok(U(a.checked_add(b).ok_or("index overflow")?)),
        (Op::Add, V(a), V(b)) if a.len() == b.len() => Ok(V(a.iter().zip(b).map(|(a,b)| a + b).collect())),
        (Op::Subtract, V(a), V(b)) if a.len() == b.len() => Ok(V(a.iter().zip(b).map(|(a,b)| a - b).collect())),
        (Op::Multiply, F(a), M(b)) => Ok(M(b.into_iter().map(|c| c.into_iter().map(|v| a * v).collect()).collect())),
        (Op::Add, M(a), M(b)) if a.len() == b.len() => {
            Ok(M(a.iter().zip(b).map(|(a,b)| a.iter().zip(b).map(|(a,b)| a + b).collect()).collect()))
        }
        (Op::Equal, V(a), V(b)) if a.len() == b.len() => Ok(BV(a.iter().zip(b).map(|(a,b)| *a == b).collect())),
        (Op::Divide, V(a), F(b)) => {
            if b == 0.0 { return Err(DIVIDE_ZERO.into()); }
            Ok(V(a.into_iter().map(|v| v / b).collect()))
        }
        // Naga lowers vector/scalar division to a component-wise vector divide
        // after splatting the scalar. Execute exactly that IR, not a shader copy.
        (Op::Divide, V(a), V(b)) => {
            if a.len() != b.len() { return Err("component-wise divide dimensions differ".into()); }
            if b.contains(&0.0) { return Err(DIVIDE_ZERO.into()); }
            Ok(V(a.into_iter().zip(b).map(|(a,b)| a/b).collect()))
        }
        (Op::Multiply, M(a), V(b)) if a.len() == b.len() => {
            let mut result = vec![0.0; a[0].len()];
            for (column, weight) in a.iter().zip(b) {
                for (result, value) in result.iter_mut().zip(column) { *result += value * weight; }
            }
            Ok(V(result))
        }
        other => Err(format!("unsupported IR binary: {other:?}")),
    }
}

struct Frame<'a> {
    module: &'a naga::Module,
    function: &'a naga::Function,
    args: Vec<Value>,
    values: HashMap<usize, Value>,
    locals: HashMap<usize, Value>,
    buffers: &'a Buffers,
}
impl Frame<'_> {
    fn expr(&mut self, handle: naga::Handle<E>) -> Result<Value> {
        if let Some(value) = self.values.get(&handle.index()) { return Ok(value.clone()); }
        let value = match self.function.expressions[handle].clone() {
            E::Literal(naga::Literal::F32(value)) => Value::F(value),
            E::Literal(naga::Literal::U32(value)) => Value::U(value),
            E::GlobalVariable(global) => match &self.module.global_variables[global].binding {
                Some(at) if at.group == 2 => Value::Buffer(at.binding, Vec::new()),
                _ => return Err("unsupported global variable".into()),
            },
            E::LocalVariable(local) => Value::Local(local.index()),
            E::Load { pointer } => match self.expr(pointer)? {
                Value::Buffer(binding, path) => self.buffers.load(binding, &path)?,
                Value::Local(local) => self.locals.get(&local).cloned().ok_or("read of an unset local")?,
                _ => return Err("pointer required".into()),
            },
            E::Access { base, index } => match (self.expr(base)?, self.expr(index)?) {
                (Value::Buffer(binding, mut path), Value::U(index)) => {
                    path.push(index as usize);
                    Value::Buffer(binding, path)
                }
                _ => return Err("unsupported dynamic access".into()),
            },
            E::FunctionArgument(index) => self.args[index as usize].clone(),
            E::AccessIndex { base, index } => match self.expr(base)? {
                Value::M(columns) => Value::V(columns[index as usize].clone()),
                Value::V(values) => Value::F(values[index as usize]),
                Value::UV(values) => Value::U(values[index as usize]),
                Value::Buffer(binding, mut path) => {
                    path.push(index as usize);
                    Value::Buffer(binding, path)
                }
                _ => return Err("unsupported access".into()),
            },
            E::Compose { ty, components } => match self.module.types[ty].inner {
                naga::TypeInner::Vector { .. } => {
                    let mut result = Vec::new();
                    for component in components {
                        match self.expr(component)? {
                            Value::V(part) => result.extend(part),
                            part => result.push(scalar(part)?),
                        }
                    }
                    Value::V(result)
                }
                naga::TypeInner::Matrix { .. } => {
                    let mut result = Vec::new();
                    for component in components { result.push(vector(self.expr(component)?)?); }
                    Value::M(result)
                }
                _ => return Err("unsupported composition".into()),
            },
            E::Splat { size, value } => Value::V(vec![scalar(self.expr(value)?)?; size as usize]),
            E::Swizzle { size, vector: source, pattern } => {
                let source = vector(self.expr(source)?)?;
                Value::V(pattern[..size as usize].iter().map(|axis| source[*axis as usize]).collect())
            }
            E::Binary { op, left, right } => binary(op, self.expr(left)?, self.expr(right)?)?,
            E::Math { fun, arg, arg1, .. } => {
                let a = vector(self.expr(arg)?)?;
                match fun {
                    Math::Cross => {
                        let b = vector(self.expr(arg1.ok_or("missing cross argument")?)?)?;
                        if a.len() != 3 || b.len() != 3 { return Err("cross dimensions".into()); }
                        Value::V(vec![a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]])
                    }
                    Math::Dot => {
                        let b = vector(self.expr(arg1.ok_or("missing dot argument")?)?)?;
                        if a.len() != b.len() { return Err("dot dimensions".into()); }
                        Value::F(a.iter().zip(b).map(|(a,b)| a*b).sum())
                    }
                    Math::Normalize => {
                        let length = a.iter().map(|v| v*v).sum::<f32>().sqrt();
                        if length == 0.0 { return Err(NORMALIZE_ZERO.into()); }
                        if !length.is_finite() { return Err("nonfinite normalization length".into()); }
                        Value::V(a.iter().map(|v| v/length).collect())
                    }
                    _ => return Err(format!("unsupported math: {fun:?}")),
                }
            }
            E::Relational { fun: naga::RelationalFunction::All, argument } => match self.expr(argument)? {
                Value::BV(values) => Value::B(values.into_iter().all(|v| v)),
                _ => return Err("all requires bool vector".into()),
            },
            other => return Err(format!("unsupported actual shader expression: {other:?}")),
        };
        self.values.insert(handle.index(), value.clone());
        Ok(value)
    }
    fn block(&mut self, block: &naga::Block) -> Result<Option<Value>> {
        for statement in block {
            match statement {
                S::Emit(range) => for expression in range.clone() { self.expr(expression)?; },
                S::Return { value } => return value.map(|h| self.expr(h)).transpose(),
                S::Store { pointer, value } => {
                    let Value::Local(local) = self.expr(*pointer)? else { return Err("only locals are written".into()); };
                    let value = self.expr(*value)?;
                    self.locals.insert(local, value);
                }
                S::If { condition, accept, reject } => {
                    let Value::B(condition) = self.expr(*condition)? else { return Err("boolean condition required".into()); };
                    if let Some(value) = self.block(if condition { accept } else { reject })? { return Ok(Some(value)); }
                }
                S::Block(block) => if let Some(value) = self.block(block)? { return Ok(Some(value)); },
                S::Call { function, arguments, result } => {
                    let mut args = Vec::new();
                    for argument in arguments { args.push(self.expr(*argument)?); }
                    let value = call(self.module, *function, args, self.buffers)?;
                    self.values.insert(result.ok_or("value-returning call required")?.index(), value);
                }
                other => return Err(format!("unsupported actual shader statement: {other:?}")),
            }
        }
        Ok(None)
    }
}
fn call(module: &naga::Module, handle: naga::Handle<naga::Function>, args: Vec<Value>, buffers: &Buffers) -> Result<Value> {
    let function = &module.functions[handle];
    let mut frame = Frame { module, function, args, values: HashMap::new(), locals: HashMap::new(), buffers };
    frame.block(&function.body)?.ok_or_else(|| "missing shader return".into())
}
/// The one function of the shader whose name ends so (composing puts its module before it).
fn named(module: &naga::Module, name: &str) -> Result<naga::Handle<naga::Function>> {
    let functions: Vec<_> = module.functions.iter()
        .filter(|(_, f)| f.name.as_deref().is_some_and(|full| full.ends_with(name))).collect();
    if functions.len() != 1 { return Err(format!("one actual {name} function required")); }
    Ok(functions[0].0)
}
pub fn normal(module: &naga::Module, matrix: [[f32; 4]; 4], normal: [f32; 3]) -> Result<[f32; 3]> {
    let args = vec![Value::M(matrix.map(Vec::from).into()), Value::V(normal.into())];
    let result = vector(call(module, named(module, "skin_normals")?, args, &Buffers::default())?)?;
    result.try_into().map_err(|_| "normal dimensions".into())
}
/// The matrix that the skinning function `name` blends for one vertex, from `eye` where it
/// takes one.
pub fn blend(
    module: &naga::Module,
    name: &str,
    buffers: &Buffers,
    joints: [u32; 4],
    weights: [f32; 4],
    eye: Option<[f32; 3]>,
) -> Result<[[f32; 4]; 4]> {
    let mut args = vec![Value::UV(joints.into()), Value::V(weights.into()), Value::U(0)];
    args.extend(eye.map(|eye| Value::V(eye.into())));
    let Value::M(columns) = call(module, named(module, name)?, args, buffers)? else {
        return Err("matrix required".into());
    };
    let columns: Vec<[f32; 4]> =
        columns.into_iter().map(|c| c.try_into().map_err(|_| "column dimensions".to_owned())).collect::<Result<_>>()?;
    columns.try_into().map_err(|_| "matrix dimensions".into())
}
