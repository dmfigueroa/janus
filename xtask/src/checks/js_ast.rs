use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ArrowFunctionExpression, BinaryExpression, BindingPattern, CallExpression, Expression,
    FormalParameters, Function, FunctionBody, IdentifierReference, ObjectPropertyKind, Statement,
    StaticMemberExpression,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::Parser;
use oxc_span::SourceType;
use oxc_syntax::{operator::BinaryOperator, scope::ScopeFlags};
use std::path::Path;

const CAPTURED_HX_ATTRIBUTES: &[&str] = &[
    "hx-get",
    "hx-post",
    "hx-put",
    "hx-patch",
    "hx-delete",
    "hx-trigger",
    "hx-target",
    "hx-swap",
];

pub fn check_script_source(file_path: &str, source: &str) -> Vec<String> {
    let mut violations = Vec::new();
    if is_grab_bag_filename(file_path) {
        violations.push(format!(
            "{file_path}: Avoid grab-bag *-helpers.js or *-utils.js modules; name each V2 script after one cohesive responsibility."
        ));
    }

    let allocator = Allocator::default();
    let source_type =
        SourceType::from_path(Path::new(file_path)).unwrap_or_else(|_| SourceType::mjs());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    let mut visitor = ScriptGuardrailVisitor::new(file_path);
    visitor.visit_program(&parsed.program);
    violations.extend(visitor.into_violations());
    violations
}

pub fn check_parameter_destructuring(file_path: &str, source: &str) -> Vec<String> {
    let allocator = Allocator::default();
    let source_type =
        SourceType::from_path(Path::new(file_path)).unwrap_or_else(|_| SourceType::mjs());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    let mut visitor = ParameterDestructuringVisitor {
        file_path,
        violations: Vec::new(),
    };
    visitor.visit_program(&parsed.program);
    visitor.violations
}

fn is_grab_bag_filename(file_path: &str) -> bool {
    let file_name = file_path.rsplit('/').next().unwrap_or(file_path);
    (file_name.ends_with("-helpers.js") && file_name.len() > "-helpers.js".len())
        || (file_name.ends_with("-utils.js") && file_name.len() > "-utils.js".len())
}

struct ScriptGuardrailVisitor<'path> {
    file_path: &'path str,
    closed_by_reported: bool,
    hx_mutation_reported: bool,
    non_htmx_http_reported: bool,
    non_literal_listener_reported: bool,
    remove_listener_reported: bool,
    rule_violations: Vec<String>,
    signal_violations: Vec<String>,
    pagehide_violations: Vec<String>,
}

impl<'path> ScriptGuardrailVisitor<'path> {
    fn new(file_path: &'path str) -> Self {
        Self {
            file_path,
            closed_by_reported: false,
            hx_mutation_reported: false,
            non_htmx_http_reported: false,
            non_literal_listener_reported: false,
            remove_listener_reported: false,
            rule_violations: Vec::new(),
            signal_violations: Vec::new(),
            pagehide_violations: Vec::new(),
        }
    }

    fn into_violations(mut self) -> Vec<String> {
        self.rule_violations.extend(self.signal_violations);
        self.rule_violations.extend(self.pagehide_violations);
        self.rule_violations
    }

    fn report_closed_by(&mut self) {
        if !self.closed_by_reported {
            self.closed_by_reported = true;
            self.rule_violations.push(format!(
                "{}: Use native <dialog closedby=\"any\"> and commandfor/command=\"request-close\" instead of JS dialog fallbacks.",
                self.file_path
            ));
        }
    }

    fn report_hx_mutation(&mut self) {
        if !self.hx_mutation_reported {
            self.hx_mutation_reported = true;
            self.rule_violations.push(format!(
                "{}: Keep hx-get, hx-post, hx-put, hx-patch, hx-delete, hx-trigger, hx-target, and hx-swap static. HTMX captures them when it processes an element, so setAttribute/removeAttribute does not change the next request. Use a dedicated element with those attributes fixed, and pass changing values through hx-vals or form fields, which HTMX reads at request time.",
                self.file_path
            ));
        }
    }

    fn report_non_htmx_http(&mut self) {
        if !self.non_htmx_http_reported {
            self.non_htmx_http_reported = true;
            self.rule_violations.push(format!(
                "{}: Use HTMX hx-* attributes for V2 browser HTTP requests instead of fetch, htmx.ajax, or XMLHttpRequest.",
                self.file_path
            ));
        }
    }

    fn report_non_literal_listener(&mut self) {
        if !self.non_literal_listener_reported {
            self.non_literal_listener_reported = true;
            self.rule_violations.push(format!(
                "{}: Register DOM listeners explicitly 1-by-1 with string literals (addEventListener(\"event\", handler, {{ signal }})) instead of looping over listener tables.",
                self.file_path
            ));
        }
    }

    fn report_remove_listener(&mut self) {
        if !self.remove_listener_reported {
            self.remove_listener_reported = true;
            self.rule_violations.push(format!(
                "{}: Tear down DOM listeners with AbortController {{ signal }} and abort() instead of removeEventListener().",
                self.file_path
            ));
        }
    }

    fn inspect_add_event_listener<'a>(&mut self, call: &CallExpression<'a>) {
        let Some(first_expr) = call
            .arguments
            .first()
            .and_then(|argument| argument.as_expression())
        else {
            return;
        };
        let Some(event_name) = string_literal_value(first_expr) else {
            self.report_non_literal_listener();
            return;
        };

        let options_expr = call
            .arguments
            .get(2)
            .and_then(|argument| argument.as_expression());
        let is_abort_once = event_name == "abort" && has_boolean_true_option(options_expr, "once");
        if !is_abort_once && !has_object_property(options_expr, "signal") {
            self.signal_violations.push(format!(
                "{}: addEventListener(\"{event_name}\", ...) must pass an options object with {{ signal }} from AbortController (or createPageController() from \"@janus/page-events\") so listeners tear down cleanly instead of leaking or using boolean capture flags.",
                self.file_path
            ));
        }

        if event_name == "pagehide" && self.file_path != "static/page-events.js" {
            let handler_aborts = call
                .arguments
                .get(1)
                .and_then(|argument| argument.as_expression())
                .is_some_and(expression_calls_abort);
            let once = has_boolean_true_option(options_expr, "once");
            if handler_aborts || once {
                self.pagehide_violations.push(format!(
                    "{}: Do not abort listeners or pass {{ once: true }} on pagehide; back-forward cache restores keep the document alive without rerunning modules. Use createPageController() from \"@janus/page-events\" instead.",
                    self.file_path
                ));
            }
        }
    }
}

impl<'a> Visit<'a> for ScriptGuardrailVisitor<'_> {
    fn visit_binary_expression(&mut self, expression: &BinaryExpression<'a>) {
        if expression.operator == BinaryOperator::In
            && string_literal_value(&expression.left) == Some("closedBy")
        {
            self.report_closed_by();
        }
        walk::walk_binary_expression(self, expression);
    }

    fn visit_static_member_expression(&mut self, member: &StaticMemberExpression<'a>) {
        if let Expression::Identifier(object) = &member.object
            && object.name == "HTMLDialogElement"
            && member.property.name == "prototype"
        {
            self.report_closed_by();
        }
        walk::walk_static_member_expression(self, member);
    }

    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        if identifier.name == "XMLHttpRequest" {
            self.report_non_htmx_http();
        }
        walk::walk_identifier_reference(self, identifier);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        match &call.callee {
            Expression::Identifier(identifier) if identifier.name == "fetch" => {
                self.report_non_htmx_http();
            }
            Expression::StaticMemberExpression(member) => {
                let property = member.property.name.as_str();
                if matches!(property, "setAttribute" | "removeAttribute")
                    && call
                        .arguments
                        .first()
                        .and_then(|argument| argument.as_expression())
                        .and_then(string_literal_value)
                        .is_some_and(|attribute| CAPTURED_HX_ATTRIBUTES.contains(&attribute))
                {
                    self.report_hx_mutation();
                } else if property == "ajax"
                    && matches!(&member.object, Expression::Identifier(ident) if ident.name == "htmx")
                {
                    self.report_non_htmx_http();
                } else if property == "removeEventListener" {
                    if call
                        .arguments
                        .first()
                        .and_then(|argument| argument.as_expression())
                        .and_then(string_literal_value)
                        .is_none()
                    {
                        self.report_non_literal_listener();
                    }
                    self.report_remove_listener();
                } else if property == "addEventListener" {
                    self.inspect_add_event_listener(call);
                }
            }
            _ => {}
        }
        walk::walk_call_expression(self, call);
    }
}

struct AbortCallFinder {
    found: bool,
}

impl<'a> Visit<'a> for AbortCallFinder {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let Expression::StaticMemberExpression(member) = &call.callee
            && member.property.name == "abort"
        {
            self.found = true;
            return;
        }
        walk::walk_call_expression(self, call);
    }
}

fn expression_calls_abort<'a>(expression: &Expression<'a>) -> bool {
    let mut finder = AbortCallFinder { found: false };
    finder.visit_expression(expression);
    finder.found
}

fn string_literal_value<'a>(expression: &'a Expression<'a>) -> Option<&'a str> {
    match expression {
        Expression::StringLiteral(literal) => Some(literal.value.as_str()),
        _ => None,
    }
}

fn has_object_property<'a>(expression: Option<&Expression<'a>>, name: &str) -> bool {
    let Some(Expression::ObjectExpression(object)) = expression else {
        return false;
    };
    object.properties.iter().any(|property| match property {
        ObjectPropertyKind::ObjectProperty(entry) => {
            entry.key.static_name().as_deref() == Some(name)
        }
        ObjectPropertyKind::SpreadProperty(_) => false,
    })
}

fn has_boolean_true_option<'a>(expression: Option<&Expression<'a>>, name: &str) -> bool {
    let Some(Expression::ObjectExpression(object)) = expression else {
        return false;
    };
    object.properties.iter().any(|property| match property {
        ObjectPropertyKind::ObjectProperty(entry) => {
            entry.key.static_name().as_deref() == Some(name)
                && matches!(&entry.value, Expression::BooleanLiteral(boolean) if boolean.value)
        }
        ObjectPropertyKind::SpreadProperty(_) => false,
    })
}

struct ParameterDestructuringVisitor<'path> {
    file_path: &'path str,
    violations: Vec<String>,
}

impl ParameterDestructuringVisitor<'_> {
    fn check_function_like<'a>(
        &mut self,
        params: &FormalParameters<'a>,
        body: Option<&FunctionBody<'a>>,
    ) {
        let names: Vec<&str> = params
            .items
            .iter()
            .filter_map(|parameter| match &parameter.pattern {
                BindingPattern::BindingIdentifier(identifier) => Some(identifier.name.as_str()),
                _ => None,
            })
            .collect();
        if names.is_empty() {
            return;
        }
        let Some(Statement::VariableDeclaration(declaration)) =
            body.and_then(|body| body.statements.first())
        else {
            return;
        };
        for declarator in &declaration.declarations {
            if !matches!(&declarator.id, BindingPattern::ObjectPattern(_)) {
                continue;
            }
            let Some(init) = declarator.init.as_ref().map(unwrap_transparent) else {
                continue;
            };
            if let Expression::Identifier(identifier) = init
                && names.contains(&identifier.name.as_str())
            {
                self.violations.push(format!(
                    "{}: Destructure this object in the parameter list (for example `({{ watchlistId, media }}: Input)`) instead of binding `{}` and destructuring it in the function body.",
                    self.file_path, identifier.name
                ));
                break;
            }
        }
    }
}

fn unwrap_transparent<'a>(mut expression: &'a Expression<'a>) -> &'a Expression<'a> {
    loop {
        match expression {
            Expression::TSAsExpression(inner) => expression = &inner.expression,
            Expression::TSNonNullExpression(inner) => expression = &inner.expression,
            Expression::TSSatisfiesExpression(inner) => expression = &inner.expression,
            Expression::TSTypeAssertion(inner) => expression = &inner.expression,
            Expression::ParenthesizedExpression(inner) => expression = &inner.expression,
            _ => return expression,
        }
    }
}

impl<'a> Visit<'a> for ParameterDestructuringVisitor<'_> {
    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.check_function_like(&function.params, function.body.as_deref());
        walk::walk_function(self, function, flags);
    }

    fn visit_arrow_function_expression(&mut self, function: &ArrowFunctionExpression<'a>) {
        if !function.expression {
            self.check_function_like(&function.params, Some(&function.body));
        }
        walk::walk_arrow_function_expression(self, function);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIALOG_TEARDOWN: &str = r#"
      document.removeEventListener("click", this.onClick);
      document.removeEventListener("watchlist-saved", this.onSaved);
      document.removeEventListener("htmx:afterSwap", this.onSwap);
      document.removeEventListener("htmx:afterSettle", this.onRefreshSettled);
      this.dialog.removeEventListener("cancel", this.onCancel);
      this.dialog.removeEventListener("close", this.restoreFocus);
      window.removeEventListener("pagehide", this.disconnect);
    "#;

    const REORDER_TEARDOWN: &str = r#"
      this.removeEventListener("keydown", this.onKeydown);
      document.removeEventListener("htmx:beforeRequest", this.onBeforeRequest);
      document.removeEventListener("htmx:beforeSwap", this.onBeforeSwap);
      document.removeEventListener("htmx:afterSwap", this.onAfterSwap);
    "#;

    const BROWSE_TEARDOWN: &str = r#"
      this.removeEventListener("htmx:beforeRequest", this.onBeforeRequest);
      this.removeEventListener("htmx:afterRequest", this.onAfterRequest);
      this.removeEventListener("htmx:afterSwap", this.onAfterSwap);
      this.removeEventListener("htmx:responseError", this.onRequestFailure);
      this.removeEventListener("htmx:sendError", this.onRequestFailure);
    "#;

    #[test]
    fn rejects_safari_closed_by_pointer_fallback() {
        let past_mistake = r#"
          const onPointerDown = (event) => {
            if (!("closedBy" in HTMLDialogElement.prototype)) {
              this.pressedOutside = pointerOutsideDialog(this.dialog, event);
            }
          };
        "#;
        let violations = check_script_source("static/item-edit-dialog.js", past_mistake);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains(r#"closedby="any""#));
    }

    #[test]
    fn rejects_non_htmx_http_calls() {
        assert_eq!(
            check_script_source("static/sample.js", r#"fetch("/watchlists")"#).len(),
            1
        );
        assert_eq!(
            check_script_source("static/sample.js", r#"htmx.ajax("GET", "/watchlists")"#).len(),
            1
        );
        assert_eq!(
            check_script_source("static/sample.js", "new XMLHttpRequest()").len(),
            1
        );
    }

    #[test]
    fn rejects_tuple_loop_event_listener_registration() {
        let past_mistake = r#"
          this.documentEvents.forEach(([type, listener]) => document.addEventListener(type, listener));
        "#;
        let violations = check_script_source("static/item-edit-dialog.js", past_mistake);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("addEventListener"));
    }

    #[test]
    fn accepts_explicit_string_literal_listeners_with_abort_controller() {
        let valid_script = r#"
          const events = new AbortController();
          const { signal } = events;
          document.addEventListener("click", this.onClick, { signal });
          source.addEventListener(
            "htmx:afterRequest",
            this.onAfterRequest,
            { signal },
          );
          this.dialog.showModal();
          events.abort();
        "#;
        assert!(check_script_source("static/item-edit-dialog.js", valid_script).is_empty());
    }

    #[test]
    fn rejects_mirrored_remove_event_listener_teardown() {
        for (file_path, source) in [
            ("static/watchlist-dialog.js", DIALOG_TEARDOWN),
            ("static/watchlist-reorder.js", REORDER_TEARDOWN),
            ("static/browse.js", BROWSE_TEARDOWN),
        ] {
            let violations = check_script_source(file_path, source);
            assert_eq!(violations.len(), 1);
            assert!(violations[0].contains("{ signal }"));
            assert!(violations[0].contains("abort()"));
            assert!(violations[0].contains(file_path));
        }
    }

    #[test]
    fn rejects_mutating_processed_htmx_verbs() {
        let past_mistake = r#"
          form.method = "get";
          form.setAttribute("action", "/watchlists/merge");
          form.setAttribute("hx-get", "/watchlists/merge");
          form.removeAttribute("hx-post");
          form.requestSubmit();
        "#;
        let violations = check_script_source("static/watchlist-merge.js", past_mistake);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("dedicated element"));
        assert!(violations[0].contains("request time"));
    }

    #[test]
    fn rejects_set_and_remove_attribute_for_every_captured_hx_name() {
        for name in CAPTURED_HX_ATTRIBUTES {
            assert_eq!(
                check_script_source(
                    "static/sample.js",
                    &format!(r#"el.setAttribute("{name}", "/x")"#)
                )
                .len(),
                1
            );
            assert_eq!(
                check_script_source("static/sample.js", &format!("el.removeAttribute('{name}')"))
                    .len(),
                1
            );
        }
        let multiline = "el.setAttribute(\n  \"hx-target\",\n  \"#watchlist-merge-form\",\n);";
        assert_eq!(check_script_source("static/sample.js", multiline).len(), 1);
    }

    #[test]
    fn accepts_hx_vals_updates() {
        let script = r#"
          if (values) source.setAttribute("hx-vals", JSON.stringify(values));
          if (values) source.removeAttribute("hx-vals");
        "#;
        assert!(check_script_source("static/watchlist-reorder.js", script).is_empty());
    }

    #[test]
    fn rejects_unconditional_pagehide_abort_teardown() {
        let past_mistake = r#"
          const events = new AbortController();
          document.addEventListener("click", onClick, { signal: events.signal });
          window.addEventListener("pagehide", () => events.abort(), { once: true });
        "#;
        let violations = check_script_source("static/watch-now-prototype.js", past_mistake);
        assert!(
            violations
                .iter()
                .any(|line| line.contains("@janus/page-events")
                    && line.contains("createPageController()"))
        );

        let with_signal = r#"
          const events = new AbortController();
          window.addEventListener("pagehide", () => events.abort(), { signal: events.signal });
        "#;
        assert_eq!(
            check_script_source("static/watch-now-prototype.js", with_signal).len(),
            1
        );
    }

    #[test]
    fn allows_shared_page_events_helper_and_non_aborting_pagehide_timers() {
        let shared_helper = r#"
          window.addEventListener("pagehide", (event) => {
            if (event.persisted) return;
            controller.abort();
          }, { signal });
        "#;
        assert!(check_script_source("static/page-events.js", shared_helper).is_empty());

        let timer_reset = r#"window.addEventListener("pagehide", clearCopyReset, { signal });"#;
        assert!(check_script_source("static/watchlist-delete-dialog.js", timer_reset).is_empty());
    }

    #[test]
    fn rejects_boolean_capture_and_signal_less_listeners() {
        let past_mistake = r#"
          document.addEventListener("error", handleBrokenImage, true);
          document.addEventListener("htmx:responseError", showResponseError);
          window.addEventListener("load", registerServiceWorker, { once: true });
        "#;
        let violations = check_script_source("static/app.js", past_mistake);
        assert_eq!(violations.len(), 3);
        assert!(violations[0].contains(r#""error""#));
        assert!(violations[0].contains("{ signal }"));
        assert!(violations[0].contains("@janus/page-events"));
        assert!(violations[1].contains(r#""htmx:responseError""#));
        assert!(violations[2].contains(r#""load""#));
    }

    #[test]
    fn accepts_signal_options_and_abort_once_cleanup() {
        let valid = r#"
          document.addEventListener("error", handleBrokenImage, { capture: true, signal });
          window.addEventListener("scroll", onScroll, { passive: true, signal: controller.signal });
          window.addEventListener("load", registerServiceWorker, { once: true, signal });
          signal.addEventListener("abort", () => observer.disconnect(), { once: true });
        "#;
        assert!(check_script_source("static/app.js", valid).is_empty());
    }

    #[test]
    fn parameter_destructuring_rejects_pr_441_input_binding() {
        let past_mistake = r#"
          type AddToWatchlistInput = {
            watchlistId: number;
            media: { id: string };
            insertionPosition?: string;
            referenceItemId?: number;
          };

          export async function addToWatchlistMutation(
            input: AddToWatchlistInput,
          ): Promise<void> {
            const { watchlistId, media, insertionPosition, referenceItemId } = input;
            void watchlistId;
            void media;
            void insertionPosition;
            void referenceItemId;
          }
        "#;
        let violations = check_parameter_destructuring("Fixture1.tsx", past_mistake);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("Destructure this object in the parameter list"));
    }

    #[test]
    fn parameter_destructuring_rejects_props_binding() {
        let source = r#"
          type Props = { blocks: string[]; itemOrderMode: string };
          export function WatchlistTimelineVirtualList(props: Props) {
            const { blocks, itemOrderMode } = props;
            return blocks.length + itemOrderMode.length;
          }
        "#;
        let violations = check_parameter_destructuring("Fixture2.tsx", source);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("Destructure this object in the parameter list"));
    }

    #[test]
    fn parameter_destructuring_allows_parameter_list_destructuring() {
        let source = r#"
          type AddToWatchlistInput = {
            watchlistId: number;
            media: { id: string };
          };

          export async function addToWatchlistMutation({
            watchlistId,
            media,
          }: AddToWatchlistInput): Promise<number> {
            return watchlistId + media.id.length;
          }
        "#;
        assert!(check_parameter_destructuring("Fixture3.tsx", source).is_empty());
    }

    #[test]
    fn parameter_destructuring_allows_keeping_object_param_without_destructure() {
        let source = r#"
          type Input = { id: string };
          export function summarize(input: Input): string {
            return input.id.toUpperCase();
          }
        "#;
        assert!(check_parameter_destructuring("Fixture4.tsx", source).is_empty());
    }

    #[test]
    fn parameter_destructuring_reports_matching_declarator_among_multiple_bindings() {
        let source = r#"
          type Input = { id: string };
          export function inspect(input: Input) {
            let cached, { id } = input;
            return id + String(cached);
          }
        "#;
        let violations = check_parameter_destructuring("Fixture5.tsx", source);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].contains("Destructure this object in the parameter list"));
        assert!(violations[0].contains("binding `input`"));
    }
}
