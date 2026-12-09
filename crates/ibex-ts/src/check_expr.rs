//! Expression type-checking and TypedIR lowering for Ibex TS (split from `check.rs`).
//!
//! Enforces strict nominal soundness, explicit `idiv`/`udiv` on integers (no silent `/` truncation),
//! bidirectional `i32`/`u32` literal inference, and zero-copy `SlabView<T>` / `ValueArray<T>` lowering.
//!
//! @ref LLP 0020#12-operators-arithmetic--bounds-semantics — sound expression checking

use oxc_ast::ast::*;
use oxc_span::GetSpan;

use crate::check::{Binding, Checker, FnCtx};
use crate::diag::TextEdit;
use crate::ir::*;
use crate::types::*;

impl Checker {
    pub(crate) fn check_expr(
        &mut self,
        expr: &Expression<'_>,
        expected: Option<Ty>,
        ctx: &mut FnCtx,
    ) -> Expr {
        let span = expr.span().start;
        match expr {
            Expression::ParenthesizedExpression(p) => self.check_expr(&p.expression, expected, ctx),
            Expression::NumericLiteral(n) => {
                let v = n.value;
                let looks_int = n
                    .raw
                    .as_ref()
                    .is_none_or(|r| !r.contains('.') && !r.contains('e') && !r.contains('E'));
                match expected {
                    Some(Ty::I32) if v.fract() == 0.0 && v >= i32::MIN as f64 && v <= i32::MAX as f64 => {
                        Expr {
                            ty: Ty::I32,
                            span,
                            brand: None,
                            kind: ExprKind::LitI32(v as i32),
                        }
                    }
                    Some(Ty::U32) if v.fract() == 0.0 && v >= 0.0 && v <= u32::MAX as f64 => Expr {
                        ty: Ty::U32,
                        span,
                        brand: None,
                        kind: ExprKind::LitU32(v as u32),
                    },
                    Some(Ty::I53)
                        if v.fract() == 0.0
                            && (-9_007_199_254_740_991.0..=9_007_199_254_740_991.0).contains(&v) =>
                    {
                        Expr {
                            ty: Ty::I53,
                            span,
                            brand: None,
                            kind: ExprKind::LitI53(v as i64),
                        }
                    }
                    None if looks_int
                        && v.fract() == 0.0
                        && v >= i32::MIN as f64
                        && v <= i32::MAX as f64 =>
                    {
                        Expr {
                            ty: Ty::I32,
                            span,
                            brand: None,
                            kind: ExprKind::LitI32(v as i32),
                        }
                    }
                    _ => Expr {
                        ty: Ty::F64,
                        span,
                        brand: None,
                        kind: ExprKind::LitF64(v),
                    },
                }
            }
            Expression::BigIntLiteral(bl) => {
                self.check_bigint_lit(bl.value.as_str(), false, expected, span)
            }
            Expression::BooleanLiteral(b) => Expr {
                ty: Ty::Bool,
                span,
                brand: None,
                kind: ExprKind::LitBool(b.value),
            },
            Expression::Identifier(id) => {
                let name = id.name.as_str();
                if name == "Infinity" {
                    return Expr {
                        ty: Ty::F64,
                        span,
                        brand: None,
                        kind: ExprKind::LitF64(f64::INFINITY),
                    };
                }
                if name == "NaN" {
                    return Expr {
                        ty: Ty::F64,
                        span,
                        brand: None,
                        kind: ExprKind::LitF64(f64::NAN),
                    };
                }
                if let Some(sym) = self.interner.get(name) {
                    if ctx.result_alias == Some(sym) {
                        return Expr::branded(ctx.ret_ty, span, ExprKind::ResultVal, ctx.ret_brand);
                    }
                    if let Some(cursor) = ctx.lookup_slab_cursor(sym).cloned() {
                        let sdef = self.types.struct_def(cursor.struct_id).clone();
                        let fields = sdef
                            .fields
                            .iter()
                            .enumerate()
                            .map(|(fidx, f)| Expr::branded(
                                f.ty,
                                span,
                                ExprKind::SlabAtField {
                                    slab: Box::new(cursor.slab.clone()),
                                    struct_id: cursor.struct_id,
                                    index: Box::new(cursor.index.clone()),
                                    field_idx: fidx,
                                    unchecked: false,
                                    range: f.range,
                                },
                                f.brand,
                            ))
                            .collect();
                        return Expr::unbranded(
                            Ty::Struct(cursor.struct_id),
                            span,
                            ExprKind::StructLit {
                                struct_id: cursor.struct_id,
                                fields,
                                eval_order: Vec::new(),
                            },
                        );
                    }
                    if let Some((binding, ty, _)) = self.lookup_binding(sym, ctx) {
                        return match binding {
                            Binding::Local(lid) => {
                                if ctx.arena_owned_bufs.contains(&lid) && !ctx.in_spec {
                                    self.diags.error(
                                        "IBX1162",
                                        span,
                                        format!("Buffer `{name}` is exclusively owned by a `BumpArena` and cannot be accessed directly"),
                                        "Direct reads, writes, or subviews on an arena's backing buffer would alias carved arena slices (`LLP 0020.021 §3.3`).",
                                        "Access scratch memory strictly through slices returned by `arenaAlloc(...)`.",
                                    );
                                }
                                Expr::branded(
                                    ty,
                                    span,
                                    ExprKind::Local(lid),
                                    ctx.local_brands.get(&lid).copied(),
                                )
                            }
                            Binding::Global(gid) => {
                                let g = &self.globals[gid.0 as usize];
                                let gb = self.global_brands.get(&gid).copied();
                                if g.is_const {
                                    match g.init.kind {
                                        ExprKind::LitI32(v) if ty == Ty::I32 => {
                                            return Expr::branded(ty, span, ExprKind::LitI32(v), gb);
                                        }
                                        ExprKind::LitU32(v) if ty == Ty::U32 => {
                                            return Expr::branded(ty, span, ExprKind::LitU32(v), gb);
                                        }
                                        ExprKind::LitI53(v) if ty == Ty::I53 => {
                                            return Expr::branded(ty, span, ExprKind::LitI53(v), gb);
                                        }
                                        _ => {}
                                    }
                                }
                                Expr::branded(ty, span, ExprKind::Global(gid), gb)
                            }
                        };
                    }
                    if ctx.lookup_bundle(sym).is_some() {
                        self.diags.error(
                            "IBX1160",
                            span,
                            format!("`ViewBundle` binding `{name}` cannot escape as a standalone value"),
                            "`ViewBundle<T>` values are non-escaping compile-time buffer groups (`LLP 0020.021 §2.2`).",
                            format!("Access a leaf field (`{name}.field`) or pass `{name}` directly to a callee taking the bundle."),
                        );
                        return err_expr(span);
                    }
                    if ctx.lookup_arena(sym).is_some() {
                        self.diags.error(
                            "IBX1162",
                            span,
                            format!("`BumpArena` handle `{name}` cannot escape as a standalone value"),
                            "Arena handles are non-escaping local cursor bindings (`LLP 0020.021 §3.3`).",
                            format!("Pass `{name}` only as the first argument to `arenaAlloc({name}, count)`."),
                        );
                        return err_expr(span);
                    }
                    if ctx.lookup_struct_view(sym).is_some() {
                        self.diags.error(
                            "IBX1087",
                            span,
                            format!("`StructView` binding `{name}` cannot be passed or returned as a standalone value"),
                            "Pass the backing `In<Uint8Array>` / `InOut<Uint8Array>` / `Out<Uint8Array>` across functions and open a zero-cost `StructView` inside the callee (`LLP 0020.015 §2.1`).",
                            format!("Use `{name}.length`, `{name}[i].field`, `{name}.get(i)`, or `{name}.set(i, row)`."),
                        );
                        return err_expr(span);
                    }
                    if self.lookup_slab_layout(sym, ctx).is_some()
                        || self.lookup_struct_view_layout(sym, ctx).is_some()
                    {
                        self.diags.error(
                            "IBX1005",
                            span,
                            format!("Compile-time layout `{name}` cannot be used as a runtime value"),
                            "Named `const` layout descriptors exist only for compile-time validation and `@ibex/prelude` Stock-Node parity.",
                            format!("Pass `{name}` only as the second argument of `openSlab` or `openStructView`."),
                        );
                        return err_expr(span);
                    }
                    if let Some(&fn_id) = self.fn_by_sym.get(&sym)
                        && matches!(expected, Some(Ty::Fn(_)))
                    {
                        let sig = self.fn_sigs[fn_id.0 as usize].clone();
                        let ptys: Vec<QualTy> = sig
                            .params
                            .iter()
                            .enumerate()
                            .map(|(i, p)| {
                                QualTy::new(
                                    p.2,
                                    sig.param_brands.get(i).copied().flatten(),
                                    sig.param_ranges.get(i).copied().flatten(),
                                )
                            })
                            .collect();
                        if ptys.iter().any(|t| matches!(t.nom.ty, Ty::Fn(_))) {
                            self.diags.error(
                                "IBX1005",
                                span,
                                format!("Higher-order function `{name}` cannot itself be passed as a callback"),
                                "Monomorphized callback arguments must be concrete functions.",
                                "Pass a concrete function or callback.",
                            );
                            return err_expr(span);
                        }
                        let ret_q = QualTy::new(sig.ret_ty, sig.ret_brand, sig.ret_range);
                        let sig_id = self.types.intern_fn_sig_qual(ptys, ret_q);
                        return Expr {
                            ty: Ty::Fn(sig_id),
                            span,
                            brand: None,
                            kind: ExprKind::FnRef(fn_id),
                        };
                    }
                    if let Some(cap_expr) = self.try_capture_outer_local(sym, name, span, ctx) {
                        return cap_expr;
                    }
                    if self.outer_capture_syms.contains(&sym) {
                        self.diags.error(
                            "IBX1019",
                            span,
                            format!("Callback cannot capture outer local `{name}`"),
                            "Callbacks may only capture scalars, view-free PODs, and direct read-only buffers.",
                            format!("Pass `{name}` as an explicit parameter to the higher-order helper instead of capturing it."),
                        );
                        return err_expr(span);
                    }
                }
                self.diags.error(
                    "IBX1009",
                    span,
                    format!("Unknown identifier `{name}`"),
                    "All identifiers in `.ibx.ts` must resolve statically to a declared local, parameter, or top-level constant.",
                    format!("Declare `{name}` or pass it as a typed parameter."),
                );
                err_expr(span)
            }
            Expression::UnaryExpression(u) => self.check_unary(u, expected, ctx),
            Expression::BinaryExpression(b) => self.check_binary(b, expected, ctx),
            Expression::LogicalExpression(l) => {
                let op = match l.operator {
                    LogicalOperator::And => BinOp::And,
                    LogicalOperator::Or => BinOp::Or,
                    LogicalOperator::Coalesce => {
                        self.diags.error(
                            "IBX1005",
                            span,
                            "`??` nullish coalescing is not needed on non-nullable POD values in v0.1",
                            "v0.1 scalars and `Value<T>` structs are never `null`/`undefined`.",
                            "Use an explicit `if` / ternary condition.",
                        );
                        return err_expr(span);
                    }
                };
                let left = self.check_expr(&l.left, Some(Ty::Bool), ctx);
                let right = self.check_expr(&l.right, Some(Ty::Bool), ctx);
                self.expect_type(Ty::Bool, left.ty, left.span, "logical operand");
                self.expect_type(Ty::Bool, right.ty, right.span, "logical operand");
                Expr::unbranded(
                    Ty::Bool,
                    span,
                    ExprKind::Bin {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                )
            }
            Expression::ConditionalExpression(c) => {
                let cond = self.check_expr(&c.test, Some(Ty::Bool), ctx);
                self.expect_type(Ty::Bool, cond.ty, cond.span, "ternary condition");
                let then_e = self.check_expr(&c.consequent, expected, ctx);
                let else_e = self.check_expr(&c.alternate, expected.or(Some(then_e.ty)), ctx);
                self.expect_type(then_e.ty, else_e.ty, c.alternate.span().start, "ternary branches");
                let tb = self.infer_expr_brand(&then_e, ctx);
                let eb = self.infer_expr_brand(&else_e, ctx);
                self.expect_brand(tb, eb, then_e.ty, c.alternate.span().start, "ternary branches");
                Expr::branded(
                    then_e.ty,
                    span,
                    ExprKind::Ternary {
                        cond: Box::new(cond),
                        then_expr: Box::new(then_e),
                        else_expr: Box::new(else_e),
                    },
                    if tb == eb { tb } else { None },
                )
            }
            Expression::CallExpression(c) => self.check_call_expr(c, expected, ctx),
            Expression::NewExpression(n) => self.check_new_expr(n, expected, ctx),
            Expression::ObjectExpression(obj) => self.check_object_lit(obj, expected, ctx),
            Expression::StaticMemberExpression(m) => self.check_static_member(m, ctx),
            Expression::ComputedMemberExpression(m) => self.check_computed_member(m, ctx),
            Expression::TSAsExpression(e) => {
                let target_ty = self.resolve_type(&e.type_annotation);
                let inner_span = e.expression.span();
                if matches!(target_ty, Ty::I32 | Ty::U32 | Ty::F64)
                    && let Some(inner_src) = self.src.get(inner_span.start as usize..inner_span.end as usize)
                {
                    let conv = match target_ty {
                        Ty::I32 => "i32",
                        Ty::U32 => "u32",
                        _ => "f64",
                    };
                    self.diags.error_with_edit(
                        "IBX1004",
                        span,
                        "Unsafe `as` type assertions are forbidden in Ibex TS",
                        "TypeScript `as` assertions are unchecked and break native soundness.",
                        format!("Use checked scalar conversion `{conv}({inner_src})`."),
                        TextEdit {
                            start: e.span.start,
                            end: e.span.end,
                            replacement: format!("{conv}({inner_src})"),
                        },
                    );
                } else {
                    self.diags.error(
                        "IBX1004",
                        span,
                        "Unsafe `as` type assertions are forbidden in Ibex TS",
                        "TypeScript `as` assertions are unchecked and break native soundness.",
                        "Use checked scalar conversions `i32(x)`, `u32(x)`, `f64(x)` (or `x | 0`, `x >>> 0`) instead.",
                    );
                }
                self.check_expr(&e.expression, expected, ctx)
            }
            Expression::TSTypeAssertion(e) => {
                self.diags.error(
                    "IBX1004",
                    span,
                    "Unsafe `<T>expr` assertions are forbidden in Ibex TS",
                    "Unchecked assertions break native soundness.",
                    "Use `i32(x)`, `u32(x)`, `f64(x)` instead.",
                );
                self.check_expr(&e.expression, expected, ctx)
            }
            Expression::TSNonNullExpression(e) => {
                let inner_span = e.expression.span();
                if let Some(inner_src) = self.src.get(inner_span.start as usize..inner_span.end as usize) {
                    self.diags.error_with_edit(
                        "IBX1004",
                        span,
                        "Unsafe `!` non-null assertions are forbidden in Ibex TS",
                        "Non-null assertions bypass static verification.",
                        "Remove `!` (Ibex TS values are non-nullable).",
                        TextEdit {
                            start: e.span.start,
                            end: e.span.end,
                            replacement: inner_src.to_owned(),
                        },
                    );
                } else {
                    self.diags.error(
                        "IBX1004",
                        span,
                        "Unsafe `!` non-null assertions are forbidden in Ibex TS",
                        "Non-null assertions bypass static verification.",
                        "Narrow explicitly with an `if` check.",
                    );
                }
                self.check_expr(&e.expression, expected, ctx)
            }
            Expression::ArrowFunctionExpression(arrow) => {
                self.check_non_capturing_arrow(arrow, expected, ctx)
            }
            Expression::FunctionExpression(_) => {
                self.diags.error(
                    "IBX1005",
                    span,
                    "Inline `function(...)` expressions are forbidden in Ibex TS",
                    "Use a named top-level `function` or a non-capturing arrow callback `(a: T) => R`.",
                    "Replace with a top-level function or non-capturing arrow.",
                );
                err_expr(span)
            }
            Expression::StringLiteral(sl) => {
                if let Some(raw_lit) = self.src.get(sl.span.start as usize..sl.span.end as usize) {
                    self.diags.error_with_edit(
                        "IBX1005",
                        span,
                        "Bare UTF-16 string literals are outside the zero-runtime Ibex TS kernel core",
                        "Ibex TS uses zero-allocation UTF-8 byte slices (`StrSlice`) instead of GC strings.",
                        format!("Wrap literal text in `bytes({raw_lit})`."),
                        TextEdit {
                            start: sl.span.start,
                            end: sl.span.end,
                            replacement: format!("bytes({raw_lit})"),
                        },
                    );
                } else {
                    self.diags.error(
                        "IBX1005",
                        span,
                        "Bare UTF-16 string literals are outside the zero-runtime Ibex TS kernel core",
                        "Ibex TS uses zero-allocation UTF-8 byte slices (`StrSlice`) instead of GC strings.",
                        "Wrap literal text in `bytes(\"...\")` for compile-time UTF-8 `StrSlice` literals.",
                    );
                }
                err_expr(span)
            }
            Expression::TaggedTemplateExpression(tt) => {
                self.diags.error(
                    "IBX1142",
                    tt.span.start,
                    "Tagged template expression is only allowed as statement-level `fmt(out, pos)\\`...\\`` or `jsonFmt(out, pos)\\`...\\``",
                    "Curried tagged formatters lower inline to sequential `BufFormatWrite` statements (`LLP 0020.018 §3.2`) and cannot appear nested inside sub-expressions.",
                    "Move the tagged template into a statement-level `const`/`let`, assignment (`pos = fmt(...)`), `return`, or expression statement.",
                );
                err_expr(span)
            }
            other => {
                self.diags.error(
                    "IBX1005",
                    other.span().start,
                    "Unsupported expression construct in `.ibx.ts`",
                    "Only statically typed scalar, `Value<T>`, union, `FixedArray`, and buffer expressions are admitted (run `ibex3c --ibx --guide` for supported syntax).",
                    "Rewrite using supported arithmetic, field access, indexing, `matchBytes`, `fmt`/`jsonFmt`, and function calls.",
                );
                err_expr(span)
            }
        }
    }

    fn check_unary(
        &mut self,
        u: &UnaryExpression<'_>,
        expected: Option<Ty>,
        ctx: &mut FnCtx,
    ) -> Expr {
        let span = u.span.start;
        match u.operator {
            UnaryOperator::UnaryNegation => {
                if let Expression::NumericLiteral(n) = &u.argument {
                    let v = -n.value;
                    let looks_int = n
                        .raw
                        .as_ref()
                        .is_none_or(|r| !r.contains('.') && !r.contains('e') && !r.contains('E'));
                    if (expected == Some(Ty::I32) || (expected.is_none() && looks_int))
                        && v.fract() == 0.0
                        && v >= i32::MIN as f64
                        && v <= i32::MAX as f64
                    {
                        return Expr {
                            ty: Ty::I32,
                            span,
                            brand: None,
                            kind: ExprKind::LitI32(v as i32),
                        };
                    }
                    if expected == Some(Ty::I53)
                        && v.fract() == 0.0
                        && (-9_007_199_254_740_991.0..=9_007_199_254_740_991.0).contains(&v)
                    {
                        return Expr {
                            ty: Ty::I53,
                            span,
                            brand: None,
                            kind: ExprKind::LitI53(v as i64),
                        };
                    }
                    return Expr {
                        ty: Ty::F64,
                        span,
                        brand: None,
                        kind: ExprKind::LitF64(v),
                    };
                }
                if let Expression::BigIntLiteral(bl) = &u.argument {
                    return self.check_bigint_lit(bl.value.as_str(), true, expected, span);
                }
                let arg = self.check_expr(&u.argument, expected, ctx);
                if arg.ty == Ty::U64 {
                    self.diags.error(
                        "IBX1090",
                        span,
                        "Unary `-` is forbidden on `u64`",
                        "In JavaScript, `-x` on a positive `BigInt` yields a negative value outside `[0, 2^64 - 1]`.",
                        "Use `u64SubWrap(0n, x)` for modular 64-bit negation or convert to `i64`.",
                    );
                    return err_expr(span);
                }
                if !arg.ty.is_numeric() && arg.ty != Ty::Error {
                    self.diags.error(
                        "IBX1003",
                        span,
                        format!("Unary `-` requires numeric operand, found `{}`", arg.ty.display(&self.types)),
                        "Only `i32`, `u32`, `i53`, `i64`, and `f64` support negation.",
                        "Pass a numeric expression.",
                    );
                    return err_expr(span);
                }
                // Strict opaque nominal brands reject unary `-` without `unbrand(...)`.
                self.expect_brand(None, self.infer_expr_brand(&arg, ctx), arg.ty, span, "unary `-`");
                // Exact-or-trap negation on `i32` / `i53` / `i64` (`0 - x` traps on `-MIN` unless proven safe!).
                if matches!(arg.ty, Ty::I32 | Ty::I53 | Ty::I64) {
                    let zero = Expr {
                        ty: arg.ty,
                        span,
                        brand: None,
                        kind: match arg.ty {
                            Ty::I32 => ExprKind::LitI32(0),
                            Ty::I53 => ExprKind::LitI53(0),
                            _ => ExprKind::LitI64(0),
                        },
                    };
                    return Expr {
                        ty: arg.ty,
                        span,
                        brand: None,
                        kind: ExprKind::I53Bin {
                            op: BinOp::Sub,
                            left: Box::new(zero),
                            right: Box::new(arg),
                            unchecked: ctx.in_spec,
                            spec_exact: ctx.in_spec,
                        },
                    };
                }
                Expr {
                    ty: arg.ty,
                    span,
                    brand: None,
                    kind: ExprKind::Un {
                        op: UnOp::Neg,
                        arg: Box::new(arg),
                    },
                }
            }
            UnaryOperator::UnaryPlus => {
                let arg = self.check_expr(&u.argument, Some(Ty::F64), ctx);
                if arg.ty.is_int64() {
                    self.diags.error(
                        "IBX1090",
                        span,
                        "Unary `+` is forbidden on `i64`/`u64`",
                        "In JavaScript, unary `+x` on a `BigInt` throws `TypeError`.",
                        "Use `f64(x)` to convert a 64-bit integer to `f64`.",
                    );
                    return err_expr(span);
                }
                self.expect_brand(None, self.infer_expr_brand(&arg, ctx), arg.ty, span, "unary `+`");
                arg
            }
            UnaryOperator::LogicalNot => {
                let arg = self.check_expr(&u.argument, Some(Ty::Bool), ctx);
                self.expect_type(Ty::Bool, arg.ty, span, "logical `!` operand");
                Expr {
                    ty: Ty::Bool,
                    span,
                    brand: None,
                    kind: ExprKind::Un {
                        op: UnOp::Not,
                        arg: Box::new(arg),
                    },
                }
            }
            UnaryOperator::BitwiseNot => {
                let hint = match expected {
                    Some(Ty::I64) => Some(Ty::I64),
                    Some(Ty::U64) => Some(Ty::U64),
                    _ => Some(Ty::I32),
                };
                let arg = self.check_expr(&u.argument, hint, ctx);
                self.expect_brand(None, self.infer_expr_brand(&arg, ctx), arg.ty, span, "bitwise `~`");
                if arg.ty == Ty::U64 {
                    self.diags.error(
                        "IBX1090",
                        span,
                        "Raw bitwise `~` is forbidden on `u64`",
                        "In JavaScript, `~0n === -1n` (outside `[0, 2^64 - 1]`).",
                        "Use `u64Not(x)` or `BigInt.asUintN(64, ~x)`.",
                    );
                    return err_expr(span);
                }
                if arg.ty == Ty::I64 {
                    return Expr::unbranded(
                        Ty::I64,
                        span,
                        ExprKind::Bit64Un {
                            op: Bit64UnOp::Not,
                            arg: Box::new(arg),
                        },
                    );
                }
                let coerced = if arg.ty == Ty::I32 || arg.ty == Ty::U32 {
                    arg
                } else {
                    Expr {
                        ty: Ty::I32,
                        span,
                        brand: None,
                        kind: ExprKind::Cast {
                            to: Ty::I32,
                            arg: Box::new(arg),
                            mode: CastMode::Wrap,
                        },
                    }
                };
                Expr {
                    ty: Ty::I32,
                    span,
                    brand: None,
                    kind: ExprKind::Un {
                        op: UnOp::BitNot,
                        arg: Box::new(coerced),
                    },
                }
            }
            UnaryOperator::Delete => {
                self.diags.error(
                    "IBX1005",
                    span,
                    "`delete` is forbidden in Ibex TS",
                    "`delete` mutates object shapes and creates array holes.",
                    "Remove `delete`; all structs and buffers have fixed layouts.",
                );
                err_expr(span)
            }
            _ => {
                self.diags.error(
                    "IBX1005",
                    span,
                    "Unsupported unary operator in `.ibx.ts` v0.1",
                    "Admitted unary operators: `-`, `+`, `!`, `~`.",
                    "Rewrite using explicit typed expressions.",
                );
                err_expr(span)
            }
        }
    }

}

pub(crate) fn is_bigint_or_neg_lit(e: &Expression<'_>) -> bool {
    match e {
        Expression::BigIntLiteral(_) => true,
        Expression::UnaryExpression(u)
            if u.operator == UnaryOperator::UnaryNegation
                && matches!(u.argument, Expression::BigIntLiteral(_)) =>
        {
            true
        }
        _ => false,
    }
}

pub(crate) fn is_numeric_or_neg_lit(e: &Expression<'_>) -> bool {
    match e {
        Expression::NumericLiteral(_) => true,
        Expression::UnaryExpression(u)
            if u.operator == UnaryOperator::UnaryNegation
                && matches!(u.argument, Expression::NumericLiteral(_)) =>
        {
            true
        }
        _ => false,
    }
}

pub(crate) fn is_print_call(callee: &Expression<'_>) -> bool {
    match callee {
        Expression::Identifier(id) => id.name == "print",
        Expression::StaticMemberExpression(m) => {
            matches!(&m.object, Expression::Identifier(o) if o.name == "console")
                && matches!(m.property.name.as_str(), "log" | "info" | "warn" | "error")
        }
        _ => false,
    }
}

pub(crate) fn expr_bitand_sign_bit_clear(e: &Expr) -> bool {
    fn is_nonneg_i31_lit(x: &Expr) -> bool {
        match x.kind {
            ExprKind::LitI32(c) => c >= 0,
            ExprKind::LitU32(c) => c <= 0x7fff_ffff,
            _ => false,
        }
    }
    matches!(
        &e.kind,
        ExprKind::Bin {
            op: BinOp::BitAnd,
            left,
            right,
        } if is_nonneg_i31_lit(left) || is_nonneg_i31_lit(right)
    )
}

#[inline]
pub(crate) fn err_expr(span: u32) -> Expr {
    Expr {
        ty: Ty::Error,
        span,
        brand: None,
        kind: ExprKind::LitI32(0),
    }
}
