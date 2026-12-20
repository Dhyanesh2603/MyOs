/**
 * Safe recursive-descent arithmetic expression evaluator.
 * Supports numeric literals, +, -, *, /, %, **, ^ (power), unary +/-,
 * parentheses, percentage-of ("20% of 150"), constants (pi, e), and
 * math functions (sqrt, sin, cos, tan, log, ln).
 * Uses zero dynamic code execution (no eval / Function).
 */

type Token =
  | { kind: 'num'; value: number }
  | { kind: 'ident'; value: string }
  | { kind: 'op'; value: string }
  | { kind: 'lparen' }
  | { kind: 'rparen' };

function tokenize(input: string): Token[] | null {
  const tokens: Token[] = [];
  let i = 0;

  while (i < input.length) {
    const ch = input[i]!;
    if (/\s/.test(ch)) {
      i++;
      continue;
    }

    if (ch === '(') {
      tokens.push({ kind: 'lparen' });
      i++;
      continue;
    }
    if (ch === ')') {
      tokens.push({ kind: 'rparen' });
      i++;
      continue;
    }
    if (ch === '*' && input[i + 1] === '*') {
      tokens.push({ kind: 'op', value: '**' });
      i += 2;
      continue;
    }
    if (ch === '+' || ch === '-' || ch === '*' || ch === '/' || ch === '%' || ch === '^') {
      tokens.push({ kind: 'op', value: ch });
      i++;
      continue;
    }

    if (/\d/.test(ch) || (ch === '.' && i + 1 < input.length && /\d/.test(input[i + 1]!))) {
      let end = i;
      let sawDot = false;
      while (end < input.length) {
        const c = input[end]!;
        if (/\d/.test(c)) {
          end++;
        } else if (c === '.' && !sawDot) {
          sawDot = true;
          end++;
        } else {
          break;
        }
      }
      if (end < input.length && (input[end] === 'e' || input[end] === 'E')) {
        let expEnd = end + 1;
        if (input[expEnd] === '+' || input[expEnd] === '-') expEnd++;
        if (expEnd < input.length && /\d/.test(input[expEnd]!)) {
          while (expEnd < input.length && /\d/.test(input[expEnd]!)) expEnd++;
          end = expEnd;
        } else {
          return null;
        }
      }
      const value = Number(input.slice(i, end));
      if (!Number.isFinite(value)) return null;
      tokens.push({ kind: 'num', value });
      i = end;
      continue;
    }

    if (/[a-zA-Z]/.test(ch)) {
      let end = i;
      while (end < input.length && /[a-zA-Z]/.test(input[end]!)) end++;
      tokens.push({ kind: 'ident', value: input.slice(i, end).toLowerCase() });
      i = end;
      continue;
    }

    return null;
  }

  return tokens;
}

export function safeEvaluateMath(raw: string): number | null {
  const q = raw.trim();
  if (!q || q.length > 256) return null;

  const percentMatch = q.match(/^([\d.]+)\s*%\s*of\s*([\d.]+)$/i);
  if (percentMatch && percentMatch[1] && percentMatch[2]) {
    const p = Number(percentMatch[1]);
    const total = Number(percentMatch[2]);
    if (Number.isFinite(p) && Number.isFinite(total)) {
      return (p / 100) * total;
    }
    return null;
  }

  const tokens = tokenize(q);
  if (!tokens || tokens.length === 0) return null;

  // Require at least one operator or function/constant identifier so bare numbers don't trigger math card
  const hasMathOp = tokens.some(
    (t) =>
      t.kind === 'op' ||
      (t.kind === 'ident' && ['sqrt', 'sin', 'cos', 'tan', 'log', 'ln', 'pi', 'e'].includes(t.value))
  );
  if (!hasMathOp) return null;

  let pos = 0;
  let depth = 0;

  const peek = () => tokens[pos];
  const consume = () => tokens[pos++];

  const parseExpression = (): number => {
    let left = parseTerm();
    while (true) {
      const t = peek();
      if (t?.kind === 'op' && (t.value === '+' || t.value === '-')) {
        consume();
        const right = parseTerm();
        left = t.value === '+' ? left + right : left - right;
      } else {
        break;
      }
    }
    return left;
  };

  const parseTerm = (): number => {
    let left = parseUnary();
    while (true) {
      const t = peek();
      if (t?.kind === 'op' && (t.value === '*' || t.value === '/' || t.value === '%')) {
        consume();
        const right = parseUnary();
        if (t.value === '*') left *= right;
        else if (t.value === '/') left /= right;
        else left %= right;
      } else {
        break;
      }
    }
    return left;
  };

  const parseUnary = (): number => {
    if (++depth > 64) throw new Error('Expression too deep');
    try {
      const t = peek();
      if (t?.kind === 'op' && t.value === '+') {
        consume();
        return parseUnary();
      }
      if (t?.kind === 'op' && t.value === '-') {
        consume();
        return -parseUnary();
      }
      return parsePower();
    } finally {
      depth--;
    }
  };

  const parsePower = (): number => {
    const base = parsePrimary();
    const t = peek();
    if (t?.kind === 'op' && (t.value === '^' || t.value === '**')) {
      consume();
      const exp = parseUnary(); // right-associative, allows 2^-3 while -2^2 === -(2^2)
      return Math.pow(base, exp);
    }
    return base;
  };

  const parsePrimary = (): number => {
    const t = consume();
    if (!t) throw new Error('Unexpected end');

    if (t.kind === 'num') return t.value;

    if (t.kind === 'lparen') {
      const val = parseExpression();
      const close = consume();
      if (close?.kind !== 'rparen') throw new Error('Missing closing parenthesis');
      return val;
    }

    if (t.kind === 'ident') {
      if (t.value === 'pi') return Math.PI;
      if (t.value === 'e') return Math.E;

      const open = consume();
      if (open?.kind !== 'lparen') throw new Error('Expected (');
      const arg = parseExpression();
      const close = consume();
      if (close?.kind !== 'rparen') throw new Error('Missing closing parenthesis');

      switch (t.value) {
        case 'sqrt':
          return Math.sqrt(arg);
        case 'sin':
          return Math.sin(arg);
        case 'cos':
          return Math.cos(arg);
        case 'tan':
          return Math.tan(arg);
        case 'log':
          return Math.log10(arg);
        case 'ln':
          return Math.log(arg);
        default:
          throw new Error('Unknown function');
      }
    }

    throw new Error('Unexpected token');
  };

  try {
    const result = parseExpression();
    if (pos !== tokens.length) return null;
    if (!Number.isFinite(result)) return null;
    return result;
  } catch {
    return null;
  }
}
