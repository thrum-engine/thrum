//! The native check of a shader file, alone and in the modules it is drawn by.

use naga::valid::{Capabilities, ValidationFlags, Validator};

use crate::{
    scan::ShaderInputField,
    source::{HookError, Placed},
};

fn located(placed: &Placed<'_>, at: Option<naga::SourceLocation>, message: &str) -> HookError {
    let inside = at
        .filter(|at| at.line_number > 1 && at.offset as usize <= placed.prefix + placed.hook.len());
    match inside {
        Some(at) => HookError {
            file: placed.name.into(),
            line: (at.line_number - 1) as usize,
            column: at.line_position as usize,
            message: message.into(),
        },
        None => placed.at_function(message),
    }
}

/// Validate a module that holds the file, and say which of its lines is wrong.
pub(crate) fn check(placed: &Placed<'_>, code: &str) -> Result<naga::Module, HookError> {
    let module = naga::front::wgsl::parse_str(code)
        .map_err(|why| located(placed, why.location(code), why.message()))?;
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|why| {
            let mut message = why.to_string();
            let mut error = std::error::Error::source(&why);
            while let Some(cause) = error {
                message.push_str(": ");
                message.push_str(&cause.to_string());
                error = cause.source();
            }
            // Of a function, a statement and what is wrong in it, the last is the shortest.
            let places = why.spans().map(|(span, _)| span.location(code));
            let narrow = places.filter(|at| at.length > 0).min_by_key(|at| at.length);
            located(placed, narrow, &message)
        })?;
    for (entry, weight) in crate::weight::weigh_module(&module) {
        if weight.total >= 40_000 {
            return Err(placed.at_function(format!(
                "{entry} expands to {} operations, limit 39999",
                weight.total
            )));
        }
    }
    Ok(module)
}

/// Check that a module of the file alone declares only what is the file's to declare, and its function as
/// [`crate::source::Function::signature`] has it. `takes` and `gives` name the types of the engine's.
pub(crate) fn own_function(
    placed: &Placed<'_>,
    code: &str,
    (name, takes): (&str, &str),
    gives: impl Fn(&naga::Type) -> bool,
    signature: &str,
) -> Result<(), HookError> {
    let module = naga::front::wgsl::parse_str(code)
        .map_err(|why| located(placed, why.location(code), why.message()))?;
    // The only globals are the engine's: the clocks, the file's `Inputs` and the pixel of a veil.
    let foreign = module.global_variables.iter().any(|(_, global)| {
        !matches!(
            global.name.as_deref(),
            Some("thrum" | "inputs" | "thrum_pixel")
        )
    });
    if !module.entry_points.is_empty() || foreign || !module.overrides.is_empty() {
        let what = placed.function.file();
        return Err(placed.at_function(format!(
            "{what} cannot define entry points, globals or overrides"
        )));
    }
    let expected = || format!("expected {signature}");
    let (id, function) = module
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some(name))
        .ok_or_else(|| placed.at_function(expected()))?;
    let takes = matches!(function.arguments.as_slice(), [argument]
        if module.types[argument.ty].name.as_deref() == Some(takes));
    let gives = function
        .result
        .as_ref()
        .is_some_and(|result| gives(&module.types[result.ty]));
    if takes && gives {
        Ok(())
    } else {
        let at = module.functions.get_span(id).location(code);
        Err(located(placed, Some(at), &expected()))
    }
}

/// Whether a type is a vector of so many `f32`s.
pub(crate) fn floats(size: naga::VectorSize) -> impl Fn(&naga::Type) -> bool {
    move |ty| {
        matches!(ty.inner, naga::TypeInner::Vector { size: held, scalar: naga::Scalar::F32 }
            if held == size)
    }
}

/// The offsets of the composed `Inputs` must be the ones that are packed, on every target.
pub(crate) fn check_layout(
    placed: &Placed<'_>,
    module: &naga::Module,
    fields: Option<&[ShaderInputField]>,
) -> Result<(), HookError> {
    let Some(fields) = fields else {
        return Ok(());
    };
    let members = module.types.iter().find_map(|(_, ty)| match &ty.inner {
        naga::TypeInner::Struct { members, .. } if ty.name.as_deref() == Some("Inputs") => {
            Some(members)
        }
        _ => None,
    });
    let laid_out = members.is_some_and(|members| {
        members.len() == fields.len()
            && members.iter().zip(fields).all(|(member, field)| {
                member.name.as_deref() == Some(field.name.as_str()) && member.offset == field.offset
            })
    });
    if laid_out {
        Ok(())
    } else {
        Err(HookError {
            file: placed.name.into(),
            line: 1,
            column: 1,
            message: "the engine could not lay out this file's Inputs".into(),
        })
    }
}
