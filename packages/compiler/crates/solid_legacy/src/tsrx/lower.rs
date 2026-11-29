//! Direct lowering from compiler-owned TSRX semantics to Oxc AST.

use std::collections::{HashMap, HashSet};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, AssignmentTarget, Expression, FormalParameterKind, FunctionBody, JSXAttributeItem,
    JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement, JSXElementName, Program,
    PropertyKey, PropertyKind, Statement, TemplateElementValue, VariableDeclarationKind,
};
use oxc_ast_visit::{VisitMut, walk_mut};
use oxc_span::{GetSpan, Span};
use oxc_str::JSStr;
use oxc_syntax::operator::{AssignmentOperator, BinaryOperator, LogicalOperator, UnaryOperator};

use solid_tsrx::{
    leaf::{LeafMap, LeafProgram},
    lower::{
        Replaced, check_control_count, check_supported, finalize_code_blocks, first_authored_start,
        generated_span, jsx_element_start, jsx_fragment_start, replace_controls, sanitize_text,
    },
};

use super::{
    semantic::{AuthoredSpan, SolidTsrxModule, TemplateSite},
    style_projection::{
        RefSetup, StyleAction, StyleProjection, is_callback_ref, is_direct_ref_target,
    },
};
use crate::style::ClassMapEntry;
use crate::{error::CompileError, shared::ast_builder::AstBuilder};

pub(crate) struct DirectLowered<'a> {
    pub program: Program<'a>,
    pub css: String,
    pub css_hash: Option<String>,
}

pub(super) fn lower<'a>(
    allocator: &'a Allocator,
    source: &str,
    semantic: &SolidTsrxModule<'_>,
    styles: &StyleProjection<'_>,
) -> Result<DirectLowered<'a>, CompileError> {
    check_supported(semantic)?;
    let mut leaves = LeafProgram::parse(allocator, source)?;
    let Some(style_owner_setups) =
        build_style_owner_setups(allocator, AstBuilder::new(allocator), &leaves, styles)
    else {
        return Err(direct_invariant(
            "a scoped style ref target could not be loaded",
        ));
    };
    check_control_count(&leaves, semantic)?;

    let marker_prefix = leaves.marker_prefix().to_string();
    let mut templates = TemplateScaffoldReplacer::new(
        AstBuilder::new(allocator),
        &leaves.map,
        &marker_prefix,
        semantic,
        source,
    );
    templates.visit_program(&mut leaves.program);
    if !templates.complete() {
        return Err(direct_invariant(
            "a template scaffold could not be replaced",
        ));
    }
    let mut style_lowerer =
        StyleScaffoldLowerer::new(AstBuilder::new(allocator), &leaves.map, styles);
    style_lowerer.visit_program(&mut leaves.program);
    if !style_lowerer.complete() {
        return Err(direct_invariant(
            "a scoped style action could not be applied",
        ));
    }

    let Replaced {
        mut code_blocks,
        function_style_owners,
        parenthesized_starts,
    } = replace_controls(allocator, &mut leaves, semantic)?;
    let dynamic_origins = semantic
        .template_sites
        .iter()
        .filter_map(|site| match site {
            TemplateSite::DynamicElement { origin } => Some(origin.span),
            _ => None,
        })
        .collect::<Vec<_>>();
    DynamicElementAnchorer {
        origins: &dynamic_origins,
    }
    .visit_program(&mut leaves.program);

    finalize_code_blocks(
        allocator,
        &mut leaves.program,
        &mut code_blocks,
        &parenthesized_starts,
    )?;
    let mut style_owners = StyleOwnerLowerer::new(
        AstBuilder::new(allocator),
        style_owner_setups,
        function_style_owners,
    );
    style_owners.visit_program(&mut leaves.program);
    if !style_owners.complete() {
        return Err(direct_invariant(&format!(
            "scoped style owners could not be located; missing {:?}, observed {:?}",
            style_owners.setups.keys().collect::<Vec<_>>(),
            style_owners.observed
        )));
    }
    sanitize_text(&mut leaves.program, source);
    let authored = allocator.alloc_str(source);
    Ok(DirectLowered {
        program: leaves.finish(authored),
        css: styles.css.clone(),
        css_hash: styles.css_hash.clone(),
    })
}

fn direct_invariant(message: &str) -> CompileError {
    CompileError::transform(format!("TSRX direct lowering invariant failed: {message}"))
}

fn build_style_owner_setups<'a>(
    allocator: &'a Allocator,
    ast: AstBuilder<'a>,
    leaves: &LeafProgram<'a>,
    styles: &StyleProjection<'_>,
) -> Option<HashMap<u32, Vec<Statement<'a>>>> {
    let mut owners = HashMap::new();
    for (owner, setups) in &styles.owner_setups {
        let mut statements = Vec::new();
        for setup in setups {
            statements.extend(build_ref_setup(allocator, ast, leaves, setup)?);
        }
        owners.insert(*owner, statements);
    }
    Some(owners)
}

fn build_ref_setup<'a>(
    allocator: &'a Allocator,
    ast: AstBuilder<'a>,
    leaves: &LeafProgram<'a>,
    setup: &RefSetup<'_>,
) -> Option<Vec<Statement<'a>>> {
    let (start, end) = setup.target.span()?;
    let target = leaves.expression(allocator, AuthoredSpan { start, end })?;
    let span = Span::default();
    if is_direct_ref_target(setup.target) {
        let target = match target {
            Expression::Identifier(target) => AssignmentTarget::AssignmentTargetIdentifier(target),
            Expression::ComputedMemberExpression(target) => {
                AssignmentTarget::ComputedMemberExpression(target)
            }
            Expression::StaticMemberExpression(target) => {
                AssignmentTarget::StaticMemberExpression(target)
            }
            Expression::PrivateFieldExpression(target) => {
                AssignmentTarget::PrivateFieldExpression(target)
            }
            _ => return None,
        };
        let value = style_class_map(ast, &setup.class_map);
        return Some(vec![ast.statement_expression(
            span,
            ast.expression_assignment(span, AssignmentOperator::Assign, target, value),
        )]);
    }
    if is_callback_ref(setup.target) {
        let value = style_class_map(ast, &setup.class_map);
        return Some(vec![ast.statement_expression(
            span,
            ast.expression_call(span, target, None, ast.vec1(Argument::from(value)), false),
        )]);
    }

    let temp = setup.temp_name.as_deref()?;
    let declaration = Statement::VariableDeclaration(ast.alloc_variable_declaration(
        span,
        VariableDeclarationKind::Let,
        ast.vec1(ast.variable_declarator(
            span,
            VariableDeclarationKind::Let,
            ast.binding_pattern_binding_identifier(span, ast.str(temp)),
            None,
            Some(target),
            false,
        )),
        false,
    ));
    let function_test = ast.expression_binary(
        span,
        ast.expression_unary(
            span,
            UnaryOperator::Typeof,
            ast.expression_identifier(span, ast.str(temp)),
        ),
        BinaryOperator::StrictEquality,
        ast.expression_string_literal(span, "function", None),
    );
    let call = ast.statement_expression(
        span,
        ast.expression_call(
            span,
            ast.expression_identifier(span, ast.str(temp)),
            None,
            ast.vec1(Argument::from(style_class_map(ast, &setup.class_map))),
            false,
        ),
    );
    let object_test = ast.expression_logical(
        span,
        ast.expression_identifier(span, ast.str(temp)),
        LogicalOperator::And,
        ast.expression_binary(
            span,
            ast.expression_unary(
                span,
                UnaryOperator::Typeof,
                ast.expression_identifier(span, ast.str(temp)),
            ),
            BinaryOperator::StrictEquality,
            ast.expression_string_literal(span, "object", None),
        ),
    );
    let current_test = ast.expression_binary(
        span,
        ast.expression_string_literal(span, "current", None),
        BinaryOperator::In,
        ast.expression_identifier(span, ast.str(temp)),
    );
    let current_assignment = style_ref_member_assignment(ast, span, temp, "current", setup);
    let value_test = ast.expression_binary(
        span,
        ast.expression_string_literal(span, "value", None),
        BinaryOperator::In,
        ast.expression_identifier(span, ast.str(temp)),
    );
    let value_assignment = style_ref_member_assignment(ast, span, temp, "value", setup);
    let object_body = ast.statement_block(
        span,
        ast.vec1(ast.statement_if(
            span,
            current_test,
            current_assignment,
            Some(ast.statement_if(span, value_test, value_assignment, None)),
        )),
    );
    Some(vec![
        declaration,
        ast.statement_if(
            span,
            function_test,
            ast.statement_block(span, ast.vec1(call)),
            Some(ast.statement_if(span, object_test, object_body, None)),
        ),
    ])
}

fn style_ref_member_assignment<'a>(
    ast: AstBuilder<'a>,
    span: Span,
    temp: &str,
    property: &str,
    setup: &RefSetup<'_>,
) -> Statement<'a> {
    let target = AssignmentTarget::StaticMemberExpression(ast.alloc_static_member_expression(
        span,
        ast.expression_identifier(span, ast.str(temp)),
        ast.identifier_name(span, ast.str(property)),
        false,
    ));
    ast.statement_expression(
        span,
        ast.expression_assignment(
            span,
            AssignmentOperator::Assign,
            target,
            style_class_map(ast, &setup.class_map),
        ),
    )
}

fn style_class_map<'a>(ast: AstBuilder<'a>, entries: &[ClassMapEntry]) -> Expression<'a> {
    let properties = ast.vec_from_iter(entries.iter().map(|entry| {
        let span = Span::default();
        ast.object_property_kind_object_property(
            span,
            PropertyKind::Init,
            PropertyKey::StringLiteral(ast.alloc_string_literal(
                span,
                ast.str(&entry.class_name),
                None,
            )),
            ast.expression_string_literal(span, ast.str(&entry.value), None),
            false,
            false,
            false,
        )
    }));
    ast.expression_object(Span::default(), properties)
}

struct StyleOwnerLowerer<'a> {
    ast: AstBuilder<'a>,
    setups: HashMap<u32, Vec<Statement<'a>>>,
    function_owners: HashMap<u32, u32>,
    observed: Vec<u32>,
}

impl<'a> StyleOwnerLowerer<'a> {
    fn new(
        ast: AstBuilder<'a>,
        setups: HashMap<u32, Vec<Statement<'a>>>,
        function_owners: HashMap<u32, u32>,
    ) -> Self {
        Self {
            ast,
            setups,
            function_owners,
            observed: Vec::new(),
        }
    }

    fn complete(&self) -> bool {
        self.setups.is_empty()
    }

    fn take(&mut self, start: u32) -> Option<Vec<Statement<'a>>> {
        if let Some(setups) = self.setups.remove(&start) {
            return Some(setups);
        }
        let owner = self
            .setups
            .keys()
            .copied()
            .filter(|owner| owner.abs_diff(start) <= 2)
            .min_by_key(|owner| owner.abs_diff(start))?;
        self.setups.remove(&owner)
    }

    fn wrap(
        &self,
        span: Span,
        expression: Expression<'a>,
        setups: Vec<Statement<'a>>,
    ) -> Expression<'a> {
        let mut statements = self.ast.vec_from_iter(setups);
        statements.push(self.ast.statement_return(span, Some(expression)));
        let parameters = self.ast.formal_parameters(
            span,
            FormalParameterKind::ArrowFormalParameters,
            self.ast.vec(),
            None,
        );
        let body = self.ast.function_body(span, self.ast.vec(), statements);
        let arrow = self
            .ast
            .expression_arrow_function(span, false, false, None, parameters, None, body);
        self.ast
            .expression_call(span, arrow, None, self.ast.vec(), false)
    }
}

impl<'a> VisitMut<'a> for StyleOwnerLowerer<'a> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        let start = match expression {
            Expression::JSXElement(element) => Some(jsx_element_start(element)),
            Expression::JSXFragment(fragment) => Some(jsx_fragment_start(fragment)),
            _ => None,
        };
        self.observed.extend(start);
        if let Some(setups) = start.and_then(|start| self.take(start)) {
            let span = expression.span();
            let owned = std::mem::replace(
                expression,
                self.ast.expression_null_literal(Span::default()),
            );
            *expression = self.wrap(span, owned, setups);
        }
        walk_mut::walk_expression(self, expression);
    }

    fn visit_jsx_children(&mut self, children: &mut oxc_allocator::Vec<'a, JSXChild<'a>>) {
        let old = std::mem::replace(children, self.ast.vec());
        for child in old {
            let start = match &child {
                JSXChild::Element(element) => Some(jsx_element_start(element)),
                JSXChild::Fragment(fragment) => Some(jsx_fragment_start(fragment)),
                _ => None,
            };
            self.observed.extend(start);
            if let Some(setups) = start.and_then(|start| self.take(start)) {
                let span = child.span();
                let expression = match child {
                    JSXChild::Element(element) => Expression::JSXElement(element),
                    JSXChild::Fragment(fragment) => Expression::JSXFragment(fragment),
                    _ => unreachable!("only JSX owners are wrapped"),
                };
                children.push(
                    self.ast
                        .jsx_child_expression(span, self.wrap(span, expression, setups)),
                );
            } else {
                children.push(child);
            }
        }
        walk_mut::walk_jsx_children(self, children);
    }

    fn visit_function_body(&mut self, body: &mut FunctionBody<'a>) {
        self.observed.push(body.span.start);
        let direct = self.take(body.span.start);
        let function_owner = body
            .statements
            .last()
            .and_then(|statement| match statement {
                Statement::ReturnStatement(statement) => statement.argument.as_ref(),
                _ => None,
            })
            .map(|expression| match expression {
                Expression::JSXElement(element) => jsx_element_start(element),
                Expression::JSXFragment(fragment) => jsx_fragment_start(fragment),
                expression => first_authored_start(expression).unwrap_or(expression.span().start),
            })
            .and_then(|render| self.function_owners.get(&render).copied())
            .and_then(|owner| self.setups.remove(&owner));
        if let Some(setups) = direct.or(function_owner) {
            let insert_at = body.statements.len().saturating_sub(1);
            for (offset, setup) in setups.into_iter().enumerate() {
                body.statements.insert(insert_at + offset, setup);
            }
        }
        walk_mut::walk_function_body(self, body);
    }
}

struct StyleScaffoldLowerer<'a, 'm> {
    ast: AstBuilder<'a>,
    map: &'m LeafMap,
    actions: HashMap<u32, StyleAction>,
    hashes: HashMap<u32, Vec<String>>,
}

impl<'a, 'm> StyleScaffoldLowerer<'a, 'm> {
    fn new(ast: AstBuilder<'a>, map: &'m LeafMap, styles: &StyleProjection<'_>) -> Self {
        Self {
            ast,
            map,
            actions: styles
                .actions
                .iter()
                .map(|(start, action)| (*start, action.clone()))
                .collect(),
            hashes: styles
                .element_hashes
                .iter()
                .map(|(start, hashes)| (*start, hashes.clone()))
                .collect(),
        }
    }

    fn complete(&self) -> bool {
        self.actions.is_empty() && self.hashes.is_empty()
    }

    fn action_for(&mut self, element: &JSXElement<'_>) -> Option<StyleAction> {
        self.map
            .authored_start(element.span)
            .and_then(|start| self.actions.remove(&start))
    }

    fn empty_style(element: &mut JSXElement<'a>) {
        element.children.clear();
        element.closing_element = None;
    }

    fn class_map(&self, entries: &[ClassMapEntry]) -> Expression<'a> {
        let properties = self.ast.vec_from_iter(entries.iter().map(|entry| {
            let span = Span::default();
            self.ast.object_property_kind_object_property(
                span,
                PropertyKind::Init,
                PropertyKey::StringLiteral(self.ast.alloc_string_literal(
                    span,
                    self.ast.str(&entry.class_name),
                    None,
                )),
                self.ast
                    .expression_string_literal(span, self.ast.str(&entry.value), None),
                false,
                false,
                false,
            )
        }));
        self.ast.expression_object(Span::default(), properties)
    }

    fn inject_hash(&self, element: &mut JSXElement<'a>, hash: &str) {
        let class = element
            .opening_element
            .attributes
            .iter_mut()
            .find_map(|attribute| match attribute {
                JSXAttributeItem::Attribute(attribute)
                    if matches!(
                        jsx_attribute_name(&attribute.name),
                        Some("class" | "className")
                    ) =>
                {
                    Some(attribute)
                }
                _ => None,
            });
        let Some(class) = class else {
            element
                .opening_element
                .attributes
                .push(self.ast.jsx_attribute_item_string(
                    Span::default(),
                    "class",
                    self.ast.str(hash),
                ));
            return;
        };
        match class.value.as_mut() {
            None => {
                class.value = Some(JSXAttributeValue::StringLiteral(
                    self.ast
                        .alloc_string_literal(Span::default(), self.ast.str(hash), None),
                ));
            }
            Some(JSXAttributeValue::StringLiteral(value)) => {
                value.value =
                    self.ast
                        .concat_js_str([value.value, JSStr::from(" "), JSStr::from(hash)]);
                value.raw = None;
            }
            Some(JSXAttributeValue::ExpressionContainer(container)) => {
                let Some(expression) = container.expression.as_expression_mut() else {
                    return;
                };
                let expression = std::mem::replace(
                    expression,
                    self.ast.expression_null_literal(Span::default()),
                );
                let empty = self.ast.str("");
                let suffix = self.ast.str(&format!(" {hash}"));
                let quasis = self.ast.vec_from_array([
                    self.ast.template_element(
                        Span::default(),
                        TemplateElementValue {
                            raw: empty,
                            cooked: Some(empty.into()),
                        },
                        false,
                    ),
                    self.ast.template_element(
                        Span::default(),
                        TemplateElementValue {
                            raw: suffix,
                            cooked: Some(suffix.into()),
                        },
                        true,
                    ),
                ]);
                container.expression = self
                    .ast
                    .expression_template_literal(Span::default(), quasis, self.ast.vec1(expression))
                    .into();
            }
            _ => {}
        }
    }
}

impl<'a> VisitMut<'a> for StyleScaffoldLowerer<'a, '_> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        let action = match expression {
            Expression::JSXElement(element) => self.action_for(element),
            _ => None,
        };
        match action {
            Some(StyleAction::Remove) => {
                *expression = self.ast.expression_null_literal(Span::default());
                return;
            }
            Some(StyleAction::ClassMap(entries)) => {
                *expression = self.class_map(&entries);
                return;
            }
            Some(StyleAction::EmptyElement) => {
                let Expression::JSXElement(element) = expression else {
                    unreachable!("style action was selected from a JSX element");
                };
                Self::empty_style(element);
            }
            None => {}
        }
        walk_mut::walk_expression(self, expression);
    }

    fn visit_jsx_children(&mut self, children: &mut oxc_allocator::Vec<'a, JSXChild<'a>>) {
        let old = std::mem::replace(children, self.ast.vec());
        for mut child in old {
            let action = match &child {
                JSXChild::Element(element) => self.action_for(element),
                _ => None,
            };
            match action {
                Some(StyleAction::Remove) => continue,
                Some(StyleAction::ClassMap(entries)) => {
                    let expression = self.class_map(&entries);
                    children.push(self.ast.jsx_child_expression(Span::default(), expression));
                }
                Some(StyleAction::EmptyElement) => {
                    let JSXChild::Element(element) = &mut child else {
                        unreachable!("style action was selected from a JSX element");
                    };
                    Self::empty_style(element);
                    children.push(child);
                }
                None => children.push(child),
            }
        }
        walk_mut::walk_jsx_children(self, children);
    }

    fn visit_jsx_element(&mut self, element: &mut JSXElement<'a>) {
        if let Some(start) = self.map.authored_start(element.span)
            && let Some(hashes) = self.hashes.remove(&start)
        {
            self.inject_hash(element, &hashes.join(" "));
        }
        walk_mut::walk_jsx_element(self, element);
    }
}

struct TemplateScaffoldReplacer<'a, 'm, 's> {
    ast: AstBuilder<'a>,
    map: &'m LeafMap,
    marker_prefix: &'m str,
    shorthand_names: Vec<&'s str>,
    raw_scripts: HashMap<AuthoredSpan, AuthoredSpan>,
    dynamic_spans: Vec<AuthoredSpan>,
    seen_dynamic: HashSet<usize>,
    seen_shorthand: HashSet<usize>,
    seen_raw: HashSet<AuthoredSpan>,
    source: &'s str,
}

impl<'a, 'm, 's> TemplateScaffoldReplacer<'a, 'm, 's> {
    fn new(
        ast: AstBuilder<'a>,
        map: &'m LeafMap,
        marker_prefix: &'m str,
        semantic: &'s SolidTsrxModule<'s>,
        source: &'s str,
    ) -> Self {
        let mut shorthand_names = Vec::new();
        let mut raw_scripts = HashMap::new();
        let mut dynamic_spans = Vec::new();
        for site in &semantic.template_sites {
            match site {
                TemplateSite::DynamicElement { origin, .. } => dynamic_spans.push(origin.span),
                TemplateSite::ShorthandAttribute { name, .. } => shorthand_names.push(*name),
                TemplateSite::RawTextScript(script) => {
                    raw_scripts.insert(script.origin.span, script.payload);
                }
                TemplateSite::StyleElement { .. } => {}
            }
        }
        Self {
            ast,
            map,
            marker_prefix,
            shorthand_names,
            raw_scripts,
            dynamic_spans,
            seen_dynamic: HashSet::new(),
            seen_shorthand: HashSet::new(),
            seen_raw: HashSet::new(),
            source,
        }
    }

    fn complete(&self) -> bool {
        self.seen_dynamic.len() == self.dynamic_spans.len()
            && self.seen_shorthand.len() == self.shorthand_names.len()
            && self.seen_raw.len() == self.raw_scripts.len()
    }
}

impl<'a> VisitMut<'a> for TemplateScaffoldReplacer<'a, '_, '_> {
    fn visit_jsx_element(&mut self, element: &mut JSXElement<'a>) {
        let authored = self.map.authored_extent(element.span);
        if let Some(payload) = authored.and_then(|span| self.raw_scripts.get(&span).copied()) {
            let content = &self.source[payload.start as usize..payload.end as usize];
            for child in &mut element.children {
                if let JSXChild::ExpressionContainer(container) = child {
                    container.expression = self
                        .ast
                        .expression_string_literal(Span::default(), self.ast.str(content), None)
                        .into();
                    self.seen_raw.insert(
                        authored.expect("raw script was selected from an authored element span"),
                    );
                    break;
                }
            }
        }

        for attribute in &mut element.opening_element.attributes {
            let JSXAttributeItem::Attribute(attribute) = attribute else {
                continue;
            };
            let Some(name) = jsx_attribute_name(&attribute.name) else {
                continue;
            };
            let Some(index) = marker_index(name, self.marker_prefix, "S", true) else {
                continue;
            };
            let Some(authored_name) = self.shorthand_names.get(index) else {
                continue;
            };
            attribute.name = JSXAttributeName::Identifier(
                self.ast.alloc(
                    self.ast
                        .jsx_identifier(Span::default(), self.ast.str(authored_name)),
                ),
            );
            self.seen_shorthand.insert(index);
        }

        let dynamic = jsx_element_name(&element.opening_element.name)
            .and_then(|name| marker_index(name, self.marker_prefix, "D", false));
        if let Some(index) = dynamic {
            let dynamic_name = || {
                JSXElementName::IdentifierReference(
                    self.ast
                        .alloc_identifier_reference(Span::default(), self.ast.ident("Dynamic")),
                )
            };
            element.opening_element.name = dynamic_name();
            if let Some(closing) = &mut element.closing_element {
                closing.name = dynamic_name();
            }
            for attribute in &mut element.opening_element.attributes {
                let JSXAttributeItem::Attribute(attribute) = attribute else {
                    continue;
                };
                let Some(name) = jsx_attribute_name(&attribute.name) else {
                    continue;
                };
                if marker_index(name, self.marker_prefix, "A", true) == Some(index) {
                    attribute.name = JSXAttributeName::Identifier(
                        self.ast.alloc(
                            self.ast
                                .jsx_identifier(Span::default(), self.ast.str("component")),
                        ),
                    );
                }
            }
            element.opening_element.attributes.retain(|attribute| {
                let JSXAttributeItem::Attribute(attribute) = attribute else {
                    return true;
                };
                jsx_attribute_name(&attribute.name)
                    .and_then(|name| marker_index(name, self.marker_prefix, "Z", true))
                    != Some(index)
            });
            element.children.retain(|child| {
                let JSXChild::ExpressionContainer(container) = child else {
                    return true;
                };
                let Some(expression) = container.expression.as_expression() else {
                    return true;
                };
                let Expression::CallExpression(call) = expression else {
                    return true;
                };
                call.callee.get_identifier_reference().and_then(|callee| {
                    marker_index(callee.name.as_str(), self.marker_prefix, "C", true)
                }) != Some(index)
            });
            self.seen_dynamic.insert(index);
        }

        walk_mut::walk_jsx_element(self, element);
    }
}

fn marker_index(name: &str, prefix: &str, tag: &str, suffix: bool) -> Option<usize> {
    let digits = name.strip_prefix(prefix)?.strip_prefix(tag)?;
    let digits = if suffix {
        digits.strip_suffix('_')?
    } else {
        digits
    };
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

fn jsx_element_name<'a>(name: &'a JSXElementName<'_>) -> Option<&'a str> {
    match name {
        JSXElementName::Identifier(identifier) => Some(identifier.name.as_str()),
        JSXElementName::IdentifierReference(identifier) => Some(identifier.name.as_str()),
        _ => None,
    }
}

fn jsx_attribute_name<'a>(name: &'a JSXAttributeName<'_>) -> Option<&'a str> {
    match name {
        JSXAttributeName::Identifier(identifier) => Some(identifier.name.as_str()),
        _ => None,
    }
}

struct DynamicElementAnchorer<'s> {
    origins: &'s [AuthoredSpan],
}

impl<'a> VisitMut<'a> for DynamicElementAnchorer<'_> {
    fn visit_jsx_element(&mut self, element: &mut JSXElement<'a>) {
        if element.span == Span::default()
            && jsx_element_name(&element.opening_element.name) == Some("Dynamic")
        {
            let component_start = element
                .opening_element
                .attributes
                .iter()
                .find_map(|attribute| {
                    let JSXAttributeItem::Attribute(attribute) = attribute else {
                        return None;
                    };
                    if jsx_attribute_name(&attribute.name) != Some("component") {
                        return None;
                    }
                    let Some(JSXAttributeValue::ExpressionContainer(container)) =
                        attribute.value.as_ref()
                    else {
                        return None;
                    };
                    container
                        .expression
                        .as_expression()
                        .and_then(first_authored_start)
                });
            if let Some(origin) = component_start.and_then(|start| {
                self.origins
                    .iter()
                    .find(|origin| origin.start <= start && start <= origin.end)
            }) {
                element.span = generated_span(*origin);
            }
        }
        walk_mut::walk_jsx_element(self, element);
    }
}

#[cfg(test)]
mod tests {
    use oxc_codegen::Codegen;

    use super::*;

    #[test]
    fn directly_lowers_expression_if_without_parser_scaffolds() {
        let source =
            "export const View = ({ ready }) => @if (ready) { <p>yes</p> } @else { <p>no</p> };";
        let tape = super::super::parse_tape(source, "view.tsrx").expect("TSRX tape");
        let semantic = super::super::lower_semantic(source, &tape).expect("semantic IR");
        let styles = super::super::style_projection::plan(source, "view.tsrx", &semantic)
            .unwrap_or_else(|error| panic!("styles: {}", error.message));
        let allocator = Allocator::default();
        let lowered = lower(&allocator, source, &semantic, &styles).expect("direct lowering");
        let code = Codegen::new().build(&lowered.program).code;
        assert!(code.contains("<Show"));
        assert!(!code.contains("_tsrx"));
    }

    #[test]
    fn preserves_codegen_comment_contract() {
        let source = "/*! license */ export function F(items) @{ const local = /* @__PURE__ */ factory(); @for(const item of items; key(/* key */ item.id)) { <div>{local}</div> } }";
        let allocator = Allocator::default();
        let lowered =
            super::super::run_compiler_frontend(&allocator, source, Some("comment.tsrx")).unwrap();
        assert_eq!(lowered.program.comments.len(), 3);
        let output = crate::compile(
            source,
            &crate::CompileOptions {
                filename: Some("comment.tsrx".into()),
                source_map: true,
                ..crate::CompileOptions::default()
            },
        )
        .unwrap();
        assert!(output.code.contains("license"), "{}", output.code);
    }

    #[test]
    fn codegen_comments_use_authored_utf8_offsets() {
        for generate in [
            crate::Generate::Dom,
            crate::Generate::Ssr,
            crate::Generate::Universal,
        ] {
            for value in ["🚀", "x🚀x", "é", "abcd"] {
                let source = format!(
                    "export function F(items, ready) @{{ @for(const item of items; key(item.id + \"{value}\")) {{ <div/> }} }}"
                );
                let result = std::panic::catch_unwind(|| {
                    crate::compile(
                        &source,
                        &crate::CompileOptions {
                            filename: Some("comments.tsrx".into()),
                            generate,
                            source_map: true,
                            ..crate::CompileOptions::default()
                        },
                    )
                });
                let output = result
                    .expect("codegen must not panic on authored UTF-8")
                    .expect("valid TSRX");
                let allocator = Allocator::default();
                let parsed =
                    oxc_parser::Parser::new(&allocator, &output.code, oxc_span::SourceType::mjs())
                        .parse();
                assert!(
                    parsed.diagnostics.is_empty(),
                    "invalid generated JS: {}",
                    output.code
                );
            }
        }
    }
}
