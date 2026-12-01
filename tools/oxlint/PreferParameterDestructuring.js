const transparentExpressionTypes = new Set([
  "TSAsExpression",
  "TSNonNullExpression",
  "TSSatisfiesExpression",
  "TSTypeAssertion",
]);

function unwrapExpression(node) {
  return transparentExpressionTypes.has(node?.type) ? unwrapExpression(node.expression) : node;
}

function parameterNames(params) {
  return params
    .filter((parameter) => parameter.type === "Identifier")
    .map((parameter) => parameter.name);
}

function firstBodyStatement(node) {
  if (node.body?.type !== "BlockStatement") return null;
  return node.body.body[0] ?? null;
}

function findImmediateObjectDestructureFromParameter(statement, names) {
  if (statement?.type !== "VariableDeclaration") return null;
  return (
    statement.declarations.find((declarator) => {
      if (declarator.id.type !== "ObjectPattern") return false;
      const source = unwrapExpression(declarator.init);
      return source?.type === "Identifier" && names.includes(source.name);
    }) ?? null
  );
}

export const preferParameterDestructuring = {
  meta: {
    type: "suggestion",
    docs: {
      description:
        "Prefer destructuring an object in the parameter list instead of binding it and destructuring in the body",
    },
    messages: {
      preferParameterDestructuring:
        "Destructure this object in the parameter list (for example `({ watchlistId, media }: Input)`) instead of binding `{{name}}` and destructuring it in the function body.",
    },
    schema: [],
  },
  create(context) {
    function checkFunction(node) {
      const names = parameterNames(node.params);
      if (names.length === 0) return;

      const statement = firstBodyStatement(node);
      const matchingDeclarator = findImmediateObjectDestructureFromParameter(statement, names);
      if (!matchingDeclarator) return;

      const source = unwrapExpression(matchingDeclarator.init);
      context.report({
        messageId: "preferParameterDestructuring",
        data: { name: source.name },
        node: matchingDeclarator,
      });
    }

    return {
      ArrowFunctionExpression: checkFunction,
      FunctionDeclaration: checkFunction,
      FunctionExpression: checkFunction,
    };
  },
};

export default {
  meta: {
    name: "prefer-parameter-destructuring",
  },
  rules: {
    "prefer-parameter-destructuring": preferParameterDestructuring,
  },
};
