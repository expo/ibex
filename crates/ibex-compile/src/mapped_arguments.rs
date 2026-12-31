//! Parameters that share their value with the `arguments` object of a non-strict function
//! (ECMA-262 §10.4.4).
//!
//! @ref LLP 0005.003#mapped-arguments — the object can escape, but its ordinary property reads and
//! writes stay on their usual fast paths. So the parameter goes through the object, not the reverse.

use ibex_bc::Opcode;
use oxc_ast::{
    AstKind,
    ast::{
        Argument, AssignmentTarget, BindingPattern, ChainElement, Expression, FormalParameter,
        ObjectPropertyKind, SimpleAssignmentTarget, Statement, UnaryOperator,
    },
};
use oxc_semantic::{AstNodes, SymbolId};
use oxc_span::Span;

use crate::{
    Result,
    lower::Lower,
    pool::{FxHashMap, FxHashSet},
    scope::{Analysis, SynthId, Unit},
};

const PARAMETER_GET: u16 = 606;
const PARAMETER_SET: u16 = 607;

#[derive(Default)]
pub struct MappedArguments {
    /// The cell of the parameter holds the arguments object, which has the value at this index.
    through_object: FxHashMap<SymbolId, u16>,
    /// Nothing but the function can write to its `arguments`. The parameter has its own cell, and
    /// every write also goes to this index.
    copied: FxHashMap<SymbolId, u16>,
    /// The functions with a parameter in `through_object`.
    pub(crate) functions: FxHashSet<u16>,
}

/// Flow-sensitive check for whether a sloppy function's escaping `arguments` can ever be
/// observed through a parameter binding (e.g., `if (a < 0) return b; return f.apply(this, arguments);`
/// never reads a parameter after `arguments` escapes, so no parameter-to-`arguments` link is needed).
struct ArgumentsLinkFlow<'a, 'b> {
    analysis: &'b Analysis<'a>,
    symbols: &'b FxHashMap<SymbolId, u16>,
    linked: bool,
    escaped: bool,
    live: bool,
    jump_live: bool,
    jump_escaped: bool,
    abrupt_escaped: bool,
}

impl<'a, 'b> ArgumentsLinkFlow<'a, 'b> {
    fn is_implicit_arguments(&self, expr: &Expression<'a>) -> bool {
        matches!(
            expr.without_parentheses(),
            Expression::Identifier(id) if id.name == "arguments" && self.analysis.symbol(id).is_none()
        )
    }

    fn is_arguments_member(&self, expr: &Expression<'a>) -> bool {
        match expr.without_parentheses() {
            Expression::StaticMemberExpression(m) => self.is_implicit_arguments(&m.object),
            Expression::ComputedMemberExpression(m) => self.is_implicit_arguments(&m.object),
            Expression::ChainExpression(c) => match &c.expression {
                ChainElement::StaticMemberExpression(m) => self.is_implicit_arguments(&m.object),
                ChainElement::ComputedMemberExpression(m) => self.is_implicit_arguments(&m.object),
                _ => false,
            },
            _ => false,
        }
    }

    fn escape(&mut self) {
        if self.live {
            self.escaped = true;
        }
    }

    fn check_param_read(&mut self, id: &oxc_ast::ast::IdentifierReference<'a>) {
        if self.live
            && self.escaped
            && self.analysis.symbol(id).is_some_and(|s| self.symbols.contains_key(&s))
        {
            self.linked = true;
        }
    }

    fn visit_stmts(&mut self, stmts: &[Statement<'a>]) {
        for s in stmts {
            if self.linked {
                return;
            }
            self.visit_stmt(s);
        }
    }

    fn visit_stmt(&mut self, stmt: &Statement<'a>) {
        if self.linked {
            return;
        }
        match stmt {
            Statement::EmptyStatement(_)
            | Statement::DebuggerStatement(_)
            | Statement::FunctionDeclaration(_) => {}
            Statement::BlockStatement(b) => self.visit_stmts(&b.body),
            Statement::ExpressionStatement(e) => self.visit_expr(&e.expression),
            Statement::VariableDeclaration(d) => {
                for decl in &d.declarations {
                    if !matches!(decl.id, BindingPattern::BindingIdentifier(_)) {
                        self.linked = true;
                        return;
                    }
                    if let Some(init) = &decl.init {
                        self.visit_expr(init);
                    }
                }
            }
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    self.visit_expr(arg);
                }
                if self.live && self.escaped {
                    self.abrupt_escaped = true;
                }
                self.live = false;
            }
            Statement::ThrowStatement(t) => {
                self.visit_expr(&t.argument);
                if self.live && self.escaped {
                    self.abrupt_escaped = true;
                }
                self.live = false;
            }
            Statement::BreakStatement(_) | Statement::ContinueStatement(_) => {
                if self.live {
                    self.jump_live = true;
                    if self.escaped {
                        self.jump_escaped = true;
                    }
                }
                self.live = false;
            }
            Statement::IfStatement(i) => {
                self.visit_expr(&i.test);
                let (before_esc, before_live) = (self.escaped, self.live);
                self.visit_stmt(&i.consequent);
                let (then_esc, then_live) = (self.escaped, self.live);
                (self.escaped, self.live) = (before_esc, before_live);
                if let Some(alt) = &i.alternate {
                    self.visit_stmt(alt);
                }
                self.escaped = (then_live && then_esc) || (self.live && self.escaped);
                self.live = then_live || self.live;
            }
            Statement::LabeledStatement(l) => {
                let (prev_jl, prev_je) = (self.jump_live, self.jump_escaped);
                self.visit_stmt(&l.body);
                if self.jump_live {
                    self.live = true;
                }
                if self.jump_escaped {
                    self.escaped = true;
                }
                self.jump_live = prev_jl || self.jump_live;
                self.jump_escaped = prev_je || self.jump_escaped;
            }
            Statement::WhileStatement(w) => {
                self.visit_expr(&w.test);
                let (before_esc, prev_jl, prev_je) = (self.escaped, self.jump_live, self.jump_escaped);
                let mut iter_esc = before_esc;
                for _ in 0..2 {
                    self.escaped = iter_esc;
                    self.live = true;
                    self.visit_stmt(&w.body);
                    self.escaped = self.escaped || self.jump_escaped;
                    self.live = true;
                    self.visit_expr(&w.test);
                    if !self.escaped || self.escaped == iter_esc || self.linked {
                        break;
                    }
                    iter_esc = true;
                }
                self.escaped = before_esc || self.escaped || self.jump_escaped;
                self.live = true;
                self.jump_live = prev_jl || self.jump_live;
                self.jump_escaped = prev_je || self.jump_escaped;
            }
            Statement::DoWhileStatement(d) => {
                let (before_esc, prev_jl, prev_je) = (self.escaped, self.jump_live, self.jump_escaped);
                let mut iter_esc = before_esc;
                for _ in 0..2 {
                    self.escaped = iter_esc;
                    self.live = true;
                    self.visit_stmt(&d.body);
                    self.escaped = self.escaped || self.jump_escaped;
                    self.live = true;
                    self.visit_expr(&d.test);
                    if !self.escaped || self.escaped == iter_esc || self.linked {
                        break;
                    }
                    iter_esc = true;
                }
                self.escaped = before_esc || self.escaped || self.jump_escaped;
                self.live = true;
                self.jump_live = prev_jl || self.jump_live;
                self.jump_escaped = prev_je || self.jump_escaped;
            }
            Statement::ForStatement(f) => {
                if let Some(init) = &f.init {
                    match init {
                        oxc_ast::ast::ForStatementInit::VariableDeclaration(d) => {
                            for decl in &d.declarations {
                                if !matches!(decl.id, BindingPattern::BindingIdentifier(_)) {
                                    self.linked = true;
                                    return;
                                }
                                if let Some(v) = &decl.init {
                                    self.visit_expr(v);
                                }
                            }
                        }
                        _ => {
                            if let Some(e) = init.as_expression() {
                                self.visit_expr(e);
                            } else {
                                self.linked = true;
                                return;
                            }
                        }
                    }
                }
                let (before_esc, prev_jl, prev_je) = (self.escaped, self.jump_live, self.jump_escaped);
                let mut iter_esc = before_esc;
                for _ in 0..2 {
                    self.escaped = iter_esc;
                    self.live = true;
                    if let Some(test) = &f.test {
                        self.visit_expr(test);
                    }
                    self.visit_stmt(&f.body);
                    self.escaped = self.escaped || self.jump_escaped;
                    self.live = true;
                    if let Some(upd) = &f.update {
                        self.visit_expr(upd);
                    }
                    if !self.escaped || self.escaped == iter_esc || self.linked {
                        break;
                    }
                    iter_esc = true;
                }
                self.escaped = before_esc || self.escaped || self.jump_escaped;
                self.live = true;
                self.jump_live = prev_jl || self.jump_live;
                self.jump_escaped = prev_je || self.jump_escaped;
            }
            Statement::SwitchStatement(s) => {
                self.visit_expr(&s.discriminant);
                let (before_esc, prev_jl, prev_je) = (self.escaped, self.jump_live, self.jump_escaped);
                let mut any_esc = before_esc;
                for _ in 0..2 {
                    let mut cur_esc = any_esc;
                    for case in &s.cases {
                        self.escaped = cur_esc;
                        self.live = true;
                        if let Some(test) = &case.test {
                            self.visit_expr(test);
                        }
                        self.visit_stmts(&case.consequent);
                        if self.escaped || self.jump_escaped {
                            cur_esc = true;
                        }
                    }
                    if cur_esc == any_esc || self.linked {
                        break;
                    }
                    any_esc = cur_esc;
                }
                self.escaped = before_esc || any_esc || self.jump_escaped;
                self.live = true;
                self.jump_live = prev_jl || self.jump_live;
                self.jump_escaped = prev_je || self.jump_escaped;
            }
            Statement::TryStatement(t) => {
                let (before_esc, prev_abrupt) = (self.escaped, self.abrupt_escaped);
                self.abrupt_escaped = false;
                self.visit_stmts(&t.block.body);
                let try_esc = self.escaped || self.abrupt_escaped || self.jump_escaped;
                let try_live = self.live;
                let mut catch_esc = false;
                let mut catch_live = false;
                if let Some(h) = &t.handler {
                    if h.param.as_ref().is_some_and(|p| {
                        !matches!(p.pattern, BindingPattern::BindingIdentifier(_))
                    }) {
                        self.linked = true;
                        return;
                    }
                    self.escaped = before_esc || try_esc;
                    self.live = true;
                    self.visit_stmts(&h.body.body);
                    catch_esc = self.escaped || self.abrupt_escaped || self.jump_escaped;
                    catch_live = self.live;
                }
                self.escaped = before_esc || try_esc || catch_esc;
                self.live = try_live || catch_live;
                if let Some(fin) = &t.finalizer {
                    self.live = true;
                    self.visit_stmts(&fin.body);
                }
                self.abrupt_escaped = prev_abrupt || self.abrupt_escaped;
            }
            _ => self.linked = true,
        }
    }

    fn visit_expr(&mut self, expr: &Expression<'a>) {
        if self.linked {
            return;
        }
        match expr.without_parentheses() {
            Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BigIntLiteral(_)
            | Expression::RegExpLiteral(_)
            | Expression::StringLiteral(_)
            | Expression::ThisExpression(_)
            | Expression::Super(_)
            | Expression::NewTarget(_)
            | Expression::ImportMeta(_)
            | Expression::FunctionExpression(_)
            | Expression::ArrowFunctionExpression(_) => {}
            Expression::Identifier(id) => {
                if id.name == "arguments" && self.analysis.symbol(id).is_none() {
                    self.escape();
                } else {
                    self.check_param_read(id);
                }
            }
            Expression::StaticMemberExpression(m) => {
                if self.is_implicit_arguments(&m.object) && m.property.name == "length" {
                    return;
                }
                self.visit_expr(&m.object);
            }
            Expression::ComputedMemberExpression(m) => {
                if self.is_implicit_arguments(&m.object) {
                    self.visit_expr(&m.expression);
                    if !Analysis::expr_is_numeric_arg_idx(&m.expression) {
                        self.escape();
                    }
                    return;
                }
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            Expression::PrivateFieldExpression(m) => self.visit_expr(&m.object),
            Expression::UnaryExpression(u) => {
                if u.operator == UnaryOperator::Delete && self.is_arguments_member(&u.argument) {
                    self.linked = true;
                    return;
                }
                self.visit_expr(&u.argument);
            }
            Expression::UpdateExpression(u) => {
                if matches!(
                    &u.argument,
                    SimpleAssignmentTarget::StaticMemberExpression(m) if self.is_implicit_arguments(&m.object)
                ) || matches!(
                    &u.argument,
                    SimpleAssignmentTarget::ComputedMemberExpression(m) if self.is_implicit_arguments(&m.object)
                ) {
                    self.linked = true;
                    return;
                }
                self.visit_simple_target(&u.argument);
            }
            Expression::AssignmentExpression(a) => {
                match &a.left {
                    AssignmentTarget::AssignmentTargetIdentifier(_) => {}
                    AssignmentTarget::StaticMemberExpression(m) => {
                        if self.is_implicit_arguments(&m.object) {
                            self.linked = true;
                            return;
                        }
                        self.visit_expr(&m.object);
                    }
                    AssignmentTarget::ComputedMemberExpression(m) => {
                        if self.is_implicit_arguments(&m.object) {
                            self.linked = true;
                            return;
                        }
                        self.visit_expr(&m.object);
                        self.visit_expr(&m.expression);
                    }
                    AssignmentTarget::PrivateFieldExpression(m) => self.visit_expr(&m.object),
                    _ => {
                        self.linked = true;
                        return;
                    }
                }
                self.visit_expr(&a.right);
            }
            Expression::BinaryExpression(b) => {
                self.visit_expr(&b.left);
                self.visit_expr(&b.right);
            }
            Expression::LogicalExpression(l) => {
                self.visit_expr(&l.left);
                let before = self.escaped;
                self.visit_expr(&l.right);
                self.escaped = before || self.escaped;
            }
            Expression::ConditionalExpression(c) => {
                self.visit_expr(&c.test);
                let before = self.escaped;
                self.visit_expr(&c.consequent);
                let after_c = self.escaped;
                self.escaped = before;
                self.visit_expr(&c.alternate);
                self.escaped = after_c || self.escaped;
            }
            Expression::SequenceExpression(s) => {
                for e in &s.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::CallExpression(c) => {
                if matches!(
                    c.callee.without_parentheses(),
                    Expression::Identifier(id) if id.name == "eval" && self.analysis.symbol(id).is_none()
                ) {
                    self.linked = true;
                    return;
                }
                self.visit_expr(&c.callee);
                if self.is_arguments_member(&c.callee) {
                    self.escape();
                }
                for arg in &c.arguments {
                    self.visit_arg(arg);
                }
            }
            Expression::NewExpression(n) => {
                self.visit_expr(&n.callee);
                for arg in &n.arguments {
                    self.visit_arg(arg);
                }
            }
            Expression::ArrayExpression(a) => {
                for el in &a.elements {
                    match el {
                        oxc_ast::ast::ArrayExpressionElement::SpreadElement(s) => self.visit_expr(&s.argument),
                        oxc_ast::ast::ArrayExpressionElement::Elision(_) => {}
                        _ => {
                            if let Some(e) = el.as_expression() {
                                self.visit_expr(e);
                            } else {
                                self.linked = true;
                                return;
                            }
                        }
                    }
                }
            }
            Expression::ObjectExpression(o) => {
                for prop in &o.properties {
                    match prop {
                        ObjectPropertyKind::ObjectProperty(p) => {
                            if p.computed {
                                if let Some(e) = p.key.as_expression() {
                                    self.visit_expr(e);
                                } else {
                                    self.linked = true;
                                    return;
                                }
                            }
                            self.visit_expr(&p.value);
                        }
                        ObjectPropertyKind::SpreadProperty(s) => self.visit_expr(&s.argument),
                    }
                }
            }
            Expression::TemplateLiteral(t) => {
                for e in &t.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::TaggedTemplateExpression(t) => {
                self.visit_expr(&t.tag);
                if self.is_arguments_member(&t.tag) {
                    self.escape();
                }
                for e in &t.quasi.expressions {
                    self.visit_expr(e);
                }
            }
            Expression::ChainExpression(c) => {
                let before = self.escaped;
                match &c.expression {
                    ChainElement::CallExpression(call) => {
                        self.visit_expr(&call.callee);
                        if self.is_arguments_member(&call.callee) {
                            self.escape();
                        }
                        for arg in &call.arguments {
                            self.visit_arg(arg);
                        }
                    }
                    ChainElement::StaticMemberExpression(m) => {
                        if !(self.is_implicit_arguments(&m.object) && m.property.name == "length") {
                            self.visit_expr(&m.object);
                        }
                    }
                    ChainElement::ComputedMemberExpression(m) => {
                        if self.is_implicit_arguments(&m.object) {
                            self.visit_expr(&m.expression);
                            if !Analysis::expr_is_numeric_arg_idx(&m.expression) {
                                self.escape();
                            }
                        } else {
                            self.visit_expr(&m.object);
                            self.visit_expr(&m.expression);
                        }
                    }
                    ChainElement::PrivateFieldExpression(m) => self.visit_expr(&m.object),
                    ChainElement::TSNonNullExpression(e) => self.visit_expr(&e.expression),
                }
                self.escaped = before || self.escaped;
            }
            _ => self.linked = true,
        }
    }

    fn visit_arg(&mut self, arg: &Argument<'a>) {
        match arg {
            Argument::SpreadElement(s) => self.visit_expr(&s.argument),
            _ => {
                if let Some(e) = arg.as_expression() {
                    self.visit_expr(e);
                } else {
                    self.linked = true;
                }
            }
        }
    }

    fn visit_simple_target(&mut self, target: &SimpleAssignmentTarget<'a>) {
        match target {
            SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => self.check_param_read(id),
            SimpleAssignmentTarget::StaticMemberExpression(m) => self.visit_expr(&m.object),
            SimpleAssignmentTarget::ComputedMemberExpression(m) => {
                self.visit_expr(&m.object);
                self.visit_expr(&m.expression);
            }
            SimpleAssignmentTarget::PrivateFieldExpression(m) => self.visit_expr(&m.object),
            _ => self.linked = true,
        }
    }
}

impl<'a> Analysis<'a> {
    pub(crate) fn map_arguments(&mut self, nodes: &AstNodes<'a>) {
        if self.fns_using_arguments.is_empty() {
            return;
        }
        // Track whether `arguments` escapes or is captured by a nested function.
        let mut escapes = FxHashMap::<u16, bool>::default();
        let mut captured_by_inner = FxHashSet::<u16>::default();
        for node in nodes.iter() {
            let AstKind::IdentifierReference(id) = node.kind() else { continue };
            if id.name != "arguments" || self.symbol(id).is_some() {
                continue;
            }
            let user = self.owner(node.scope_id());
            if let Some(&target) = self.fn_arguments_target.get(&user) {
                if user != target {
                    captured_by_inner.insert(target);
                }
                *escapes.entry(target).or_default() |=
                    user != target || !self.is_readonly_arguments_use(nodes, node.id(), None);
            }
        }
        for (function, escapes) in escapes {
            let Some(params) = self.functions[function as usize].params() else { continue };
            let simple = params.rest.is_none()
                && params.items.iter().all(|p| {
                    p.initializer.is_none() && matches!(p.pattern, BindingPattern::BindingIdentifier(_))
                });
            // The last of several parameters with one name gets the value.
            let symbols: FxHashMap<_, _> = params
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, p)| match &p.pattern {
                    BindingPattern::BindingIdentifier(id) => Some((id.symbol_id.get()?, i as u16)),
                    _ => None,
                })
                .collect();
            if !simple || symbols.is_empty() || self.strict_function(function) {
                continue;
            }
            let written = |symbol| {
                !self.writes[&symbol].is_empty() || !self.scoping.symbol_redeclarations(symbol).is_empty()
            };
            let any_written = symbols.keys().any(|&symbol| written(symbol));
            let any_inner_ref = symbols.keys().any(|&symbol| {
                self.scoping
                    .get_resolved_references(symbol)
                    .any(|r| self.owner(r.scope_id()) != function)
            });
            // If `arguments` escapes (e.g. `return f.apply(this, arguments)`), check whether any
            // parameter read can actually follow an escape or mutation of `arguments`.
            if escapes
                && !any_written
                && !any_inner_ref
                && !captured_by_inner.contains(&function)
                && !self.resumable.contains_key(&function)
                && !self.functions[function as usize].wide_params()
                && let Unit::Function(func) = self.functions[function as usize]
                && let Some(body) = &func.body
            {
                let mut flow = ArgumentsLinkFlow {
                    analysis: self,
                    symbols: &symbols,
                    linked: false,
                    escaped: false,
                    live: true,
                    jump_live: false,
                    jump_escaped: false,
                    abrupt_escaped: false,
                };
                flow.visit_stmts(&body.statements);
                if !flow.linked {
                    continue;
                }
            }
            // A nested function cannot reach the array that `copied` writes to.
            let through_object = escapes
                || self.resumable.contains_key(&function)
                || self.functions[function as usize].wide_params()
                || symbols.keys().any(|&symbol| {
                    self.scoping.get_resolved_references(symbol).any(|r| {
                        r.is_write() && self.owner(r.scope_id()) != function
                    })
                });
            let used = |symbol| through_object && !self.all_refs[&symbol].is_empty();
            let mapped = symbols
                .into_iter()
                .filter(|&(symbol, _)| written(symbol) || used(symbol))
                .collect::<Vec<_>>();
            for (symbol, index) in mapped {
                // No register, constant or type fact may stand for the value.
                self.captured.insert(symbol);
                self.writes.get_mut(&symbol).unwrap().push(Span::default());
                if through_object {
                    self.mapped_arguments.functions.insert(function);
                    self.mapped_arguments.through_object.insert(symbol, index);
                } else {
                    self.mapped_arguments.copied.insert(symbol, index);
                }
            }
        }
    }
}

impl Lower<'_, '_, '_> {
    /// Fill the cell of a parameter on entry. The arguments object already has the value.
    pub(crate) fn bind_mapped_parameter(&mut self, param: &FormalParameter<'_>, value: u8) -> Result<bool> {
        let BindingPattern::BindingIdentifier(id) = &param.pattern else { return Ok(false) };
        let Some(symbol) = id.symbol_id.get() else { return Ok(false) };
        let maps = &self.analysis.mapped_arguments;
        let through_object = maps.through_object.contains_key(&symbol);
        if !through_object && !maps.copied.contains_key(&symbol) {
            return Ok(false);
        }
        let mark = self.mark();
        let content = if through_object {
            let object = self.alloc()?;
            self.load_synth(object, SynthId::FnArguments(self.id))?;
            object
        } else {
            value
        };
        let cell = self.load_cell_or_spilled(symbol)?;
        self.emit_cell_store(cell, content, self.is_array_boxed(symbol))?;
        self.release(mark);
        Ok(true)
    }

    pub(crate) fn load_mapped_parameter(&mut self, dst: u8, symbol: SymbolId) -> Result<bool> {
        let Some(&index) = self.analysis.mapped_arguments.through_object.get(&symbol) else {
            return Ok(false);
        };
        let mark = self.mark();
        let (object, at) = self.mapped_slot(symbol, index)?;
        self.call_builtin(dst, PARAMETER_GET, &[object, at])?;
        self.release(mark);
        Ok(true)
    }

    /// Returns whether the parameter has no cell of its own to write to.
    pub(crate) fn store_mapped_parameter(&mut self, symbol: SymbolId, value: u8) -> Result<bool> {
        let mark = self.mark();
        if let Some(&index) = self.analysis.mapped_arguments.through_object.get(&symbol) {
            let (object, at) = self.mapped_slot(symbol, index)?;
            let ignored = self.alloc()?;
            self.call_builtin(ignored, PARAMETER_SET, &[object, at, value])?;
            self.release(mark);
            return Ok(true);
        }
        if let Some(&index) = self.analysis.mapped_arguments.copied.get(&symbol) {
            let object = self.alloc()?;
            let count = self.alloc()?;
            let at = self.alloc()?;
            self.load_synth(object, SynthId::FnArguments(self.id))?;
            self.emit(Opcode::GetLength, &[count, object]);
            self.number(at, index.into())?;
            let put = self.ir.label();
            let done = self.ir.label();
            self.ir.branch(Opcode::JLess, &[at, count], put);
            self.ir.jump(done);
            self.ir.bind(put);
            self.emit(Opcode::PutByVal, &[object, at, value]);
            self.ir.bind(done);
            self.release(mark);
        }
        Ok(false)
    }

    fn mapped_slot(&mut self, symbol: SymbolId, index: u16) -> Result<(u8, u8)> {
        let object = self.alloc()?;
        let at = self.alloc()?;
        let cell = self.load_cell_or_spilled(symbol)?;
        self.emit_cell_load(object, cell, self.is_array_boxed(symbol))?;
        self.number(at, index.into())?;
        Ok((object, at))
    }
}
