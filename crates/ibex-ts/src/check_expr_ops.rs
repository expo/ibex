//! Binary, wrapping, and scalar/buffer operator type-checking (split from `check_expr.rs`).

use oxc_ast::ast::*;
use oxc_span::GetSpan;

use crate::check::{Checker, FnCtx, extract_const_i32_expr};
use crate::check_expr::{
    err_expr, expr_bitand_sign_bit_clear, is_bigint_or_neg_lit, is_numeric_or_neg_lit,
};
use crate::diag::TextEdit;
use crate::ir::*;
use crate::types::*;

impl Checker {
    pub(crate) fn check_binary(
        &mut self,
        b: &BinaryExpression<'_>,
        expected: Option<Ty>,
        ctx: &mut FnCtx,
    ) -> Expr {
        let span = b.span.start;

        // Explicit JS wrapping points: `(a + b) | 0`, `(a - b) | 0`, `(a * b) | 0` -> wrapping `i32`;
        // `(a + b) >>> 0`, `(a - b) >>> 0`, `(a * b) >>> 0` -> wrapping `u32`;
        // `x | 0` / `x >>> 0` -> explicit modular conversion (`CastMode::Wrap`)!
        if b.operator == BinaryOperator::BitwiseOR && extract_const_i32_expr(&b.right) == Some(0) {
            if let Some(wrapped) = self.try_check_wrapping_arith(&b.left, Ty::I32, span, ctx) {
                return wrapped;
            }
            let lhs = self.check_expr(&b.left, Some(Ty::I32), ctx);
            if lhs.ty.is_int64() {
                self.diags.error(
                    "IBX1090",
                    span,
                    "Bitwise `x | 0` is forbidden on `i64`/`u64`",
                    "In JavaScript, `BigInt | 0` throws `TypeError`.",
                    "Use `i32Wrap(x)` or `i32(x)` to convert a 64-bit integer to `i32`.",
                );
                return err_expr(span);
            }
            self.expect_brand(None, self.infer_expr_brand(&lhs, ctx), lhs.ty, span, "bitwise `| 0`");
            if lhs.ty == Ty::I32 {
                return Expr::unbranded(lhs.ty, span, lhs.kind);
            }
            if lhs.ty.is_numeric() {
                return Expr {
                    ty: Ty::I32,
                    span,
                    brand: None,
                    kind: ExprKind::Cast {
                        to: Ty::I32,
                        arg: Box::new(lhs),
                        mode: CastMode::Wrap,
                    },
                };
            }
        }
        if b.operator == BinaryOperator::ShiftRightZeroFill
            && extract_const_i32_expr(&b.right) == Some(0)
        {
            if let Some(wrapped) = self.try_check_wrapping_arith(&b.left, Ty::U32, span, ctx) {
                return wrapped;
            }
            let lhs = self.check_expr(&b.left, Some(Ty::U32), ctx);
            if lhs.ty.is_int64() {
                self.diags.error(
                    "IBX1091",
                    span,
                    "Bitwise `x >>> 0` is forbidden on `i64`/`u64`",
                    "In JavaScript, `BigInt >>> 0` throws `TypeError`.",
                    "Use `u32Wrap(x)` or `u32(x)` to convert a 64-bit integer to `u32`.",
                );
                return err_expr(span);
            }
            self.expect_brand(None, self.infer_expr_brand(&lhs, ctx), lhs.ty, span, "bitwise `>>> 0`");
            if lhs.ty == Ty::U32 {
                return lhs;
            }
            if lhs.ty.is_numeric() {
                return Expr {
                    ty: Ty::U32,
                    span,
                    brand: None,
                    kind: ExprKind::Cast {
                        to: Ty::U32,
                        arg: Box::new(lhs),
                        mode: CastMode::Wrap,
                    },
                };
            }
        }

        let op = match b.operator {
            BinaryOperator::Addition => BinOp::Add,
            BinaryOperator::Subtraction => BinOp::Sub,
            BinaryOperator::Multiplication => BinOp::Mul,
            BinaryOperator::Division => BinOp::Div,
            BinaryOperator::Remainder => BinOp::Mod,
            BinaryOperator::BitwiseAnd => BinOp::BitAnd,
            BinaryOperator::BitwiseOR => BinOp::BitOr,
            BinaryOperator::BitwiseXOR => BinOp::BitXor,
            BinaryOperator::ShiftLeft => BinOp::Shl,
            BinaryOperator::ShiftRight => BinOp::Shr,
            BinaryOperator::ShiftRightZeroFill => BinOp::UShr,
            BinaryOperator::StrictEquality => BinOp::Eq,
            BinaryOperator::StrictInequality => BinOp::Neq,
            BinaryOperator::LessThan => BinOp::Lt,
            BinaryOperator::LessEqualThan => BinOp::Le,
            BinaryOperator::GreaterThan => BinOp::Gt,
            BinaryOperator::GreaterEqualThan => BinOp::Ge,
            BinaryOperator::Equality | BinaryOperator::Inequality => {
                let strict_op = if b.operator == BinaryOperator::Equality { "===" } else { "!==" };
                let ls = b.left.span();
                let rs = b.right.span();
                if let (Some(l_src), Some(r_src)) = (
                    self.src.get(ls.start as usize..ls.end as usize),
                    self.src.get(rs.start as usize..rs.end as usize),
                ) {
                    self.diags.error_with_edit(
                        "IBX1005",
                        span,
                        "Loose `==`/`!=` is forbidden in Ibex TS",
                        "Loose equality performs implicit runtime JS coercions.",
                        format!("Use strict `{strict_op}` (or run `ibex3c --ibx --fix`)."),
                        TextEdit {
                            start: b.span.start,
                            end: b.span.end,
                            replacement: format!("{l_src} {strict_op} {r_src}"),
                        },
                    );
                } else {
                    self.diags.error(
                        "IBX1005",
                        span,
                        "Loose `==`/`!=` is forbidden in Ibex TS",
                        "Loose equality performs implicit runtime JS coercions.",
                        "Use strict `===` or `!==`.",
                    );
                }
                return err_expr(span);
            }
            _ => {
                self.diags.error(
                    "IBX1005",
                    span,
                    "Unsupported binary operator in `.ibx.ts` v0.1",
                    "Use standard arithmetic, bitwise, or comparison operators.",
                    "Rewrite using explicit arithmetic or `Math.pow`.",
                );
                return err_expr(span);
            }
        };

        // Support string-literal union tag comparisons: `u.kind === "credit"` / `"credit" !== u.kind`!
        if matches!(op, BinOp::Eq | BinOp::Neq) {
            if let Expression::StringLiteral(sl) = &b.right {
                let left = self.check_expr(&b.left, None, ctx);
                if let ExprKind::UnionTag { union_id, .. } = left.kind {
                    let s = sl.value.as_str().unwrap_or("");
                    if let Some(arm) = self.types.union_def(union_id).find_arm_by_str(s) {
                        let right = Expr {
                            ty: Ty::I32,
                            span: sl.span.start,
                            brand: None,
                            kind: ExprKind::LitI32(arm.tag),
                        };
                        return self.check_bin_op(op, left, right, span, ctx.in_spec);
                    }
                    self.diags.error(
                        "IBX1009",
                        sl.span.start,
                        format!(
                            "Union `{}` has no arm with `kind: \"{s}\"`",
                            self.types.union_def(union_id).name
                        ),
                        "String-literal `kind` comparisons must match a declared variant tag.",
                        "Use one of the union's declared `kind` string literals.",
                    );
                    return err_expr(span);
                }
            } else if let Expression::StringLiteral(sl) = &b.left {
                let right = self.check_expr(&b.right, None, ctx);
                if let ExprKind::UnionTag { union_id, .. } = right.kind {
                    let s = sl.value.as_str().unwrap_or("");
                    if let Some(arm) = self.types.union_def(union_id).find_arm_by_str(s) {
                        let left = Expr {
                            ty: Ty::I32,
                            span: sl.span.start,
                            brand: None,
                            kind: ExprKind::LitI32(arm.tag),
                        };
                        return self.check_bin_op(op, left, right, span, ctx.in_spec);
                    }
                    self.diags.error(
                        "IBX1009",
                        sl.span.start,
                        format!(
                            "Union `{}` has no arm with `kind: \"{s}\"`",
                            self.types.union_def(union_id).name
                        ),
                        "String-literal `kind` comparisons must match a declared variant tag.",
                        "Use one of the union's declared `kind` string literals.",
                    );
                    return err_expr(span);
                }
            }
        }

        let is_bit = matches!(
            op,
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr | BinOp::UShr
        );
        let is_cmp = matches!(
            op,
            BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        );

        let hint = if is_bit {
            match expected {
                Some(Ty::U32) => Some(Ty::U32),
                Some(Ty::I64) => Some(Ty::I64),
                Some(Ty::U64) => Some(Ty::U64),
                _ => Some(Ty::I32),
            }
        } else if is_cmp {
            None
        } else {
            expected.filter(|t| t.is_numeric())
        };

        // Bidirectional check: if one side is an integer/BigInt literal and the other
        // is a typed variable/expression, infer the literal's type from the typed side!
        let left_is_lit = is_numeric_or_neg_lit(&b.left) || is_bigint_or_neg_lit(&b.left);
        let right_is_lit = is_numeric_or_neg_lit(&b.right) || is_bigint_or_neg_lit(&b.right);
        let (left, right) = if left_is_lit && !right_is_lit && (hint.is_none() || is_bit) {
            let r = self.check_expr(&b.right, if is_bit { hint } else { None }, ctx);
            let l_hint = if is_bit {
                if r.ty.is_int64() {
                    Some(r.ty)
                } else if expected == Some(Ty::U32) || r.ty == Ty::U32 {
                    Some(Ty::U32)
                } else {
                    Some(Ty::I32)
                }
            } else {
                Some(r.ty)
            };
            let l = self.check_expr(&b.left, l_hint, ctx);
            (l, r)
        } else {
            let l = self.check_expr(
                &b.left,
                if is_bit {
                    expected.filter(|t| matches!(t, Ty::I32 | Ty::U32 | Ty::I64 | Ty::U64))
                } else {
                    hint
                },
                ctx,
            );
            let r_hint = if right_is_lit || is_bit {
                Some(l.ty)
            } else {
                hint.or(Some(l.ty))
            };
            let r = self.check_expr(&b.right, r_hint, ctx);
            (l, r)
        };

        if matches!(op, BinOp::Div | BinOp::Mod) && (left.ty.is_int64() || right.ty.is_int64()) {
            self.expect_type(left.ty, right.ty, span, "64-bit integer division");
            let div_op = match (left.ty, op) {
                (Ty::I64, BinOp::Div) => IntDivOp::CheckedI64Div,
                (Ty::I64, BinOp::Mod) => IntDivOp::CheckedI64Mod,
                (Ty::U64, BinOp::Div) => IntDivOp::CheckedU64Div,
                _ => IntDivOp::CheckedU64Mod,
            };
            return Expr::unbranded(
                left.ty,
                span,
                ExprKind::IntDiv {
                    op: div_op,
                    left: Box::new(left),
                    right: Box::new(right),
                    unchecked: false,
                },
            );
        }
        if matches!(op, BinOp::Div | BinOp::Mod)
            && (left.ty.is_index_int() || right.ty.is_index_int())
        {
            let fn_name = match (op, left.ty) {
                (BinOp::Div, Ty::U32) => "udiv",
                (BinOp::Div, _) => "idiv",
                (BinOp::Mod, Ty::U32) => "umod",
                (BinOp::Mod, _) => "imod",
                _ => "idiv",
            };
            let ls = b.left.span();
            let rs = b.right.span();
            if let (Some(l_src), Some(r_src)) = (
                self.src.get(ls.start as usize..ls.end as usize),
                self.src.get(rs.start as usize..rs.end as usize),
            ) {
                self.diags.error_with_edit(
                    "IBX1012",
                    span,
                    "Bare `/` and `%` are forbidden on `i32`/`u32` operands",
                    "In TypeScript/JavaScript `/` is floating-point division; silently truncating `/` on `i32` causes subtle bugs and breaks JS intuition.",
                    format!("Use explicit `{fn_name}({l_src}, {r_src})` for truncating 32-bit integer arithmetic, or `f64(a) / f64(b)` for floating-point division."),
                    TextEdit {
                        start: b.span.start,
                        end: b.span.end,
                        replacement: format!("{fn_name}({l_src}, {r_src})"),
                    },
                );
                return err_expr(span);
            }
        }

        if left.ty != Ty::Error && right.ty != Ty::Error {
            let lb = self.infer_expr_brand(&left, ctx);
            let rb = self.infer_expr_brand(&right, ctx);
            let is_cmp = matches!(op, BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
            if is_cmp {
                let l_lit = matches!(left.kind, ExprKind::LitI32(_) | ExprKind::LitU32(_) | ExprKind::LitI53(_) | ExprKind::LitF64(_));
                let r_lit = matches!(right.kind, ExprKind::LitI32(_) | ExprKind::LitU32(_) | ExprKind::LitI53(_) | ExprKind::LitF64(_));
                if lb != rb && !((lb.is_some() && r_lit) || (rb.is_some() && l_lit)) {
                    self.expect_brand(lb, rb, left.ty, span, "comparison");
                }
            } else {
                self.expect_brand(None, lb, left.ty, left.span, "arithmetic operation");
                self.expect_brand(None, rb, right.ty, right.span, "arithmetic operation");
            }
        }
        let res = self.check_bin_op(op, left, right, span, ctx.in_spec);
        // Stock-Node-exact `u32` sign-bit-clear bitmask (`(x >>> 24) & 0xff` in `u32` context, `LLP 0020.028 §4`).
        // @ref LLP 0020.028#4-pillar-3--compound-assignment-soundness-fix--stock-node-exact-u32-bitmask — sign-bit-clear & cast
        if op == BinOp::BitAnd
            && expected == Some(Ty::U32)
            && res.ty == Ty::I32
            && expr_bitand_sign_bit_clear(&res)
        {
            return Expr::unbranded(
                Ty::U32,
                span,
                ExprKind::Cast {
                    to: Ty::U32,
                    arg: Box::new(res),
                    mode: CastMode::Checked { unchecked: true },
                },
            );
        }
        res
    }

    fn try_check_wrapping_arith(
        &mut self,
        expr: &Expression<'_>,
        target_ty: Ty,
        span: u32,
        ctx: &mut FnCtx,
    ) -> Option<Expr> {
        let mut inner = expr;
        while let Expression::ParenthesizedExpression(p) = inner {
            inner = &p.expression;
        }
        let wrapped = match inner {
            Expression::UnaryExpression(u)
                if u.operator == UnaryOperator::UnaryNegation
                    && !matches!(u.argument, Expression::NumericLiteral(_)) =>
            {
                let arg = self.check_wrapping_operand(&u.argument, target_ty, ctx);
                self.expect_brand(None, self.infer_expr_brand(&arg, ctx), arg.ty, u.span.start, "wrapping negation");
                if !matches!(arg.ty, Ty::I32 | Ty::U32) {
                    return None;
                }
                Expr {
                    ty: arg.ty,
                    span: u.span.start,
                    brand: None,
                    kind: ExprKind::Un {
                        op: UnOp::Neg,
                        arg: Box::new(arg),
                    },
                }
            }
            Expression::BinaryExpression(b)
                if matches!(
                    b.operator,
                    BinaryOperator::Addition
                        | BinaryOperator::Subtraction
                        | BinaryOperator::Multiplication
                ) =>
            {
                self.check_wrapping_bin(b, target_ty, ctx)
            }
            _ => return None,
        };
        if wrapped.ty == target_ty {
            Some(wrapped)
        } else {
            Some(Expr {
                ty: target_ty,
                span,
                brand: None,
                kind: ExprKind::Cast {
                    to: target_ty,
                    arg: Box::new(wrapped),
                    mode: CastMode::Wrap,
                },
            })
        }
    }

    fn check_wrapping_operand(
        &mut self,
        expr: &Expression<'_>,
        target_ty: Ty,
        ctx: &mut FnCtx,
    ) -> Expr {
        let mut inner = expr;
        while let Expression::ParenthesizedExpression(p) = inner {
            inner = &p.expression;
        }
        match inner {
            Expression::BinaryExpression(b)
                if matches!(
                    b.operator,
                    BinaryOperator::Addition
                        | BinaryOperator::Subtraction
                        | BinaryOperator::Multiplication
                ) =>
            {
                self.check_wrapping_bin(b, target_ty, ctx)
            }
            Expression::UnaryExpression(u)
                if u.operator == UnaryOperator::UnaryNegation
                    && !matches!(u.argument, Expression::NumericLiteral(_)) =>
            {
                let arg = self.check_wrapping_operand(&u.argument, target_ty, ctx);
                self.expect_brand(None, self.infer_expr_brand(&arg, ctx), arg.ty, u.span.start, "wrapping negation");
                if matches!(arg.ty, Ty::I32 | Ty::U32) {
                    Expr {
                        ty: arg.ty,
                        span: u.span.start,
                        brand: None,
                        kind: ExprKind::Un {
                            op: UnOp::Neg,
                            arg: Box::new(arg),
                        },
                    }
                } else {
                    self.check_expr(expr, Some(target_ty), ctx)
                }
            }
            _ => self.check_expr(expr, Some(target_ty), ctx),
        }
    }

    fn check_wrapping_bin(
        &mut self,
        b: &BinaryExpression<'_>,
        target_ty: Ty,
        ctx: &mut FnCtx,
    ) -> Expr {
        let op = match b.operator {
            BinaryOperator::Addition => BinOp::Add,
            BinaryOperator::Subtraction => BinOp::Sub,
            BinaryOperator::Multiplication => BinOp::Mul,
            _ => unreachable!(),
        };
        let left_is_lit = is_numeric_or_neg_lit(&b.left);
        let right_is_lit = is_numeric_or_neg_lit(&b.right);
        let (left, right) = if left_is_lit && !right_is_lit {
            let r = self.check_wrapping_operand(&b.right, target_ty, ctx);
            let l = self.check_expr(&b.left, Some(r.ty), ctx);
            (l, r)
        } else {
            let l = self.check_wrapping_operand(&b.left, target_ty, ctx);
            let r = if right_is_lit {
                self.check_expr(&b.right, Some(l.ty), ctx)
            } else {
                self.check_wrapping_operand(&b.right, l.ty, ctx)
            };
            (l, r)
        };
        if left.ty != Ty::Error && right.ty != Ty::Error {
            let lb = self.infer_expr_brand(&left, ctx);
            let rb = self.infer_expr_brand(&right, ctx);
            self.expect_brand(None, lb, left.ty, left.span, "wrapping arithmetic");
            self.expect_brand(None, rb, right.ty, right.span, "wrapping arithmetic");
        }
        if !matches!(left.ty, Ty::I32 | Ty::U32) || left.ty != right.ty {
            return self.check_bin_op(op, left, right, b.span.start, ctx.in_spec);
        }
        Expr {
            ty: left.ty,
            span: b.span.start,
            brand: None,
            kind: ExprKind::Bin {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
        }
    }

    pub(crate) fn is_readonly_buf(&self, buf: &Expr, ctx: &FnCtx) -> bool {
        match &buf.kind {
            ExprKind::Local(lid) => ctx.local(*lid).is_readonly,
            ExprKind::Global(gid) => self.globals[gid.0 as usize].is_readonly,
            ExprKind::Subarray { base, .. } | ExprKind::StrSlice { base, .. } => {
                self.is_readonly_buf(base, ctx)
            }
            ExprKind::ConstTable(_) | ExprKind::BytesLit(_) => true,
            _ => matches!(buf.ty, Ty::BytesView | Ty::StrSlice | Ty::SlabView(_)),
        }
    }

    pub(crate) fn check_bin_op(
        &mut self,
        op: BinOp,
        left: Expr,
        right: Expr,
        span: u32,
        in_spec: bool,
    ) -> Expr {
        if left.ty == Ty::Error || right.ty == Ty::Error {
            return err_expr(span);
        }

        // Forbid `===` / `!==` on `Value<T>` structs, unions, and `FixedArray<T, N>`!
        if matches!(op, BinOp::Eq | BinOp::Neq) {
            if matches!(left.ty, Ty::Simd(_)) || matches!(right.ty, Ty::Simd(_)) {
                self.diags.error(
                    "IBX1008",
                    span,
                    format!(
                        "Reference equality (`===`/`!==`) is forbidden on SIMD vector `{}`",
                        left.ty.display(&self.types)
                    ),
                    "SIMD vectors have no object identity; use lane-wise comparison intrinsics (`i32x4Eq`, `u8x16Eq` + `u8x16Bitmask`).",
                    "Compare vectors using lane-wise SIMD comparison intrinsics.",
                );
                return err_expr(span);
            }
            if matches!(left.ty, Ty::FixedArray(_, _)) || matches!(right.ty, Ty::FixedArray(_, _)) {
                self.diags.error(
                    "IBX1083",
                    span,
                    format!(
                        "Reference equality (`===`/`!==`) is forbidden on immutable value array `{}`",
                        left.ty.display(&self.types)
                    ),
                    "`FixedArray<T, N>` is passed by value in native/Wasm and has no object identity (`LLP 0020.014 §2.3`).",
                    "Compare individual elements explicitly in a loop.",
                );
                return err_expr(span);
            }
            if matches!(left.ty, Ty::Struct(_) | Ty::Union(_))
                || matches!(right.ty, Ty::Struct(_) | Ty::Union(_))
            {
                self.diags.error(
                    "IBX1007",
                    span,
                    format!(
                        "Reference equality (`===`/`!==`) is forbidden on `Value<T>` type `{}`",
                        left.ty.display(&self.types)
                    ),
                    "`Value<T>` structs have no pointer identity so native AOT can pass them in registers/stack without `SC6001` divergence from JS objects.",
                    "Compare individual fields explicitly (e.g. `a.x === b.x && a.y === b.y`).",
                );
                return err_expr(span);
            }
            self.expect_type(left.ty, right.ty, span, "equality comparison");
            return Expr {
                ty: Ty::Bool,
                span,
                brand: None,
                kind: ExprKind::Bin {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }

        // Reject bare `/` and `%` on `i32`/`u32` (LLP 0020 §1.2 — panel unanimous amendment!).
        if matches!(op, BinOp::Div | BinOp::Mod) && (left.ty.is_int64() || right.ty.is_int64()) {
            self.expect_type(left.ty, right.ty, span, "64-bit integer division");
            let div_op = match (left.ty, op) {
                (Ty::I64, BinOp::Div) => IntDivOp::CheckedI64Div,
                (Ty::I64, BinOp::Mod) => IntDivOp::CheckedI64Mod,
                (Ty::U64, BinOp::Div) => IntDivOp::CheckedU64Div,
                _ => IntDivOp::CheckedU64Mod,
            };
            return Expr::unbranded(
                left.ty,
                span,
                ExprKind::IntDiv {
                    op: div_op,
                    left: Box::new(left),
                    right: Box::new(right),
                    unchecked: false,
                },
            );
        }
        if matches!(op, BinOp::Div | BinOp::Mod)
            && (left.ty.is_index_int() || right.ty.is_index_int())
        {
            let fn_hint = match (op, left.ty) {
                (BinOp::Div, Ty::U32) => "udiv(a, b)",
                (BinOp::Div, _) => "idiv(a, b)",
                (BinOp::Mod, Ty::U32) => "umod(a, b)",
                (BinOp::Mod, _) => "imod(a, b)",
                _ => "idiv(a, b)",
            };
            self.diags.error(
                "IBX1012",
                span,
                "Bare `/` and `%` are forbidden on `i32`/`u32` operands",
                "In TypeScript/JavaScript `/` is floating-point division; silently truncating `/` on `i32` causes subtle bugs and breaks JS intuition.",
                format!("Use explicit `{fn_hint}` for truncating 32-bit integer arithmetic, or `f64(a) / f64(b)` for floating-point division."),
            );
            return err_expr(span);
        }

        let is_bit = matches!(
            op,
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr | BinOp::UShr
        );
        if is_bit {
            if left.ty.is_int64() || right.ty.is_int64() {
                if matches!(op, BinOp::Shl | BinOp::Shr | BinOp::UShr) {
                    let code = if op == BinOp::UShr && left.ty == Ty::U64 {
                        "IBX1090"
                    } else {
                        "IBX1091"
                    };
                    self.diags.error(
                        code,
                        span,
                        "Raw `<<`, `>>`, and `>>>` are forbidden on `i64`/`u64`",
                        "JS BigInt shifts throw on `>>>` and do not mask shift counts mod 64.",
                        "Use `i64Shl`, `i64Shr`, `u64Shl`, `u64Shr`, `u64Rotl`, or `u64Rotr`.",
                    );
                    return err_expr(span);
                }
                self.expect_type(left.ty, right.ty, span, "64-bit bitwise operation");
                return Expr::unbranded(
                    left.ty,
                    span,
                    ExprKind::Bin {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                );
            }
            if !matches!(left.ty, Ty::I32 | Ty::U32) || !matches!(right.ty, Ty::I32 | Ty::U32) {
                self.diags.error(
                    "IBX1003",
                    span,
                    format!(
                        "Bitwise operator requires `i32`/`u32` operands, found `{}` and `{}`",
                        left.ty.display(&self.types),
                        right.ty.display(&self.types)
                    ),
                    "Convert floats explicitly with `i32(x)` or `u32(x)` before bitwise operations.",
                    "Wrap operands with `i32(...)` or `u32(...)`.",
                );
                return err_expr(span);
            }
            // JS-faithful bitwise result domain (universal erased-TS correspondence):
            // - `>>>` is always unsigned `u32` (JS logical right shift)
            // - `& | ^ << >>` ALWAYS produce signed `i32` (matching JS ToInt32 semantics identically;
            //   wrap with `>>> 0` to obtain `u32`). Constant-masked `x & 1023` yields `i32` directly
            //   with zero cast ceremony and Tnum proves `[0, 1023]` for downstream casts/bounds!
            let out_ty = match op {
                BinOp::UShr => Ty::U32,
                _ => Ty::I32,
            };
            return Expr {
                ty: out_ty,
                span,
                brand: None,
                kind: ExprKind::Bin {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }

        if !left.ty.is_numeric() || !right.ty.is_numeric() {
            self.diags.error(
                "IBX1003",
                span,
                format!(
                    "Numeric operator requires numeric operands, found `{}` and `{}`",
                    left.ty.display(&self.types),
                    right.ty.display(&self.types)
                ),
                "Arithmetic and ordering operators operate only on `i32`, `u32`, and `f64`.",
                "Ensure both operands have matching numeric types.",
            );
            return err_expr(span);
        }

        self.expect_type(left.ty, right.ty, span, "binary operation");
        let res_ty = if matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            Ty::Bool
        } else {
            left.ty
        };
        // Option A (v0.7.0): ALL integer `+`, `-`, `*` on `i32`, `u32`, `i53` are exact-or-trap
        // (and mathematical exact inside specs)! Explicit wrapping uses `| 0`, `>>> 0`, or `Math.imul`.
        if res_ty.is_int() && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
            let res = Expr {
                ty: res_ty,
                span,
                brand: None,
                kind: ExprKind::I53Bin {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                    unchecked: in_spec,
                    spec_exact: in_spec,
                },
            };
            if in_spec {
                let (bits, has64) = crate::check_i64::spec_int_magnitude_bits(&res);
                if has64 && bits > 128 {
                    self.diags.error(
                        "IBX1093",
                        span,
                        "64-bit contract expression exceeds exact 128-bit magnitude representability",
                        "Mathematical contract arithmetic (`IbxI128`) represents exact signed values up to `±(2^128 - 1)`; wider chains cannot preserve exact BigInt parity.",
                        "Simplify the contract or split into bounded sub-properties.",
                    );
                    return err_expr(span);
                }
            }
            return res;
        }
        Expr {
            ty: res_ty,
            span,
            brand: None,
            kind: ExprKind::Bin {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
        }
    }

}
