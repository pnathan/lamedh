#!/usr/bin/env python3
"""Differential tester: generated programs on Rust (interpreter and JIT) and Lean.

Build both sides, then run from the repo root:

    cargo build --release
    (cd lean && lake build)
    python3 conformance/ports/diff-skin.py [--seed S] [--count N] [--out DIR]

Program number i of a run is a function of (S + i) and the feature set alone, so
`--seed K --count 1` regenerates any reported program (`--show K` prints it).

Three engines run each program:

  interp  the Rust CLI, with every generated function declared NO-COMPILE
  jit     the Rust CLI as it is: DEFUN compiles what its types allow
  lean    lamedh-core-ref with skin/world.txt (Lean Lamedh)

They are compared by stdout and exit status. Error messages are not compared
(they are not portable, KERNEL.md Part VIII). The last form of a program is
printed with PRIN1, so its value is part of stdout.

Each disagreement is shrunk (delta debugging on the program's tree, keeping the
same pair of engines apart in the same way) and written to DIR as a source file
and as a conformance case whose EXPECT is what Rust prints. Nothing is added to
the corpus: a case that Lean fails also needs a known-divergence line, which is
a maintainer's decision (conformance/README.md).

Left out on purpose: fuel (#809), random numbers, and RPLACA, RPLACD, NREVERSE
and NCONC (#817), float32, transcendental functions, EXPT with a float exponent,
non-ASCII case mapping and COMPILED-P. Feature groups that Lean is known not to
have are off unless named: --with defun-star.

An uncaught error on both sides is agreement only if Lean's reason is not a
missing feature that Rust has. A probe that catches its own error hides the
reason.

Exit status: 0 when all agree, 1 when any program disagrees.

--self-test plants a fault in the Lean world and fails unless the tool finds it
and shrinks it.
"""
import argparse
import importlib.util
import os
import random
import re
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

# The world list and the process runner of the port runner.
_spec = importlib.util.spec_from_file_location('run_skin', os.path.join(HERE, 'run-skin.py'))
run_skin = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(run_skin)

OPTIONAL = ('defun-star',)
BATCH = 25   # programs per Lean process
INT_MAX = 2**63 - 1
INT_MIN = -2**63

# ---------------------------------------------------------------------------
# Trees. A form is a list; an atom is a str (written as it is), an int, or Str.
# A Frozen list is never edited inside by the shrinker: it keeps a loop or a
# recursion finite.


class Str(str):
    pass


class Frozen(list):
    pass


QUOTES = {'quote': "'", 'quasiquote': '`', 'unquote': ',', 'unquote-splicing': ',@'}


def render(x):
    if isinstance(x, Str):
        return '"' + x.replace('\\', '\\\\').replace('"', '\\"').replace('\n', '\\n') + '"'
    if isinstance(x, list):
        if len(x) == 2 and isinstance(x[0], str) and x[0] in QUOTES:
            return QUOTES[x[0]] + render(x[1])
        return '(' + ' '.join(render(y) for y in x) + ')'
    return str(x)


def defined_names(forms):
    return [f[1] for f in forms
            if isinstance(f, list) and len(f) > 2 and f[0] in ('defun', 'defun*')
            and isinstance(f[1], str)]


def source(forms, interp=False):
    """The text of a program. The last form is printed."""
    if not forms:
        forms = ['()']
    lines = []
    if interp and defined_names(forms):
        lines.append(render(['declaim', ['no-compile'] + defined_names(forms)]))
    if interp:   # DEFUN* compiles even under NO-COMPILE
        forms = [['defun'] + f[1:] if isinstance(f, list) and f and f[0] == 'defun*' else f
                 for f in forms]
    lines += [render(f) for f in forms[:-1]]
    lines.append(render(['prin1', forms[-1]]))
    return '\n'.join(lines) + '\n'


def writes_output(forms):
    return re.search(r'\((?:princ|prin1|print|terpri)(?=[ )])', '\n'.join(map(render, forms))) is not None


# ---------------------------------------------------------------------------
# Generator. Expressions are built by the type they should have, so that most
# programs run to a value; a few are wrong on purpose.

SMALL = [0, 1, 2, 3, 5, 7, 10, -1, -2, -7, 100, 255, 1000]
EDGE = [INT_MAX, INT_MIN, INT_MAX - 1, INT_MIN + 1, 2**31, -2**31, 2**32, 3037000500, 63, 64]
WORDS = ['', 'a', 'ab', 'Hello', 'lamedh', 'x y', 'a,b,c', '42', '-7', 'q"q', 'tab\\t']
SYMS = ['a', 'b', 'c', 'foo', 'bar', 'k1', 'x-y']
FLOATS = ['0.0', '-0.0', '1.5', '-2.25', '100.0', '0.1', '1e300', '3.0', '1e-7', '2.5',
          '-2.5', '1e19', '1.7976931348623157e308', '5e-324', '9007199254740993.0']
CHARS = ['#\\a', '#\\Z', '#\\0', '#\\space', '#\\newline']


class Gen:
    def __init__(self, seed, features):
        self.r = random.Random(seed)
        self.features = features
        self.kernels = []   # (name, arity, recursive): integer functions
        self.helpers = []   # (name, parameter types, result type)
        self.macros = []    # names
        self.records = []   # (name, field names)
        self.counter = 0
        self.dynamic = None   # (variable, function reading it)
        self.output = self.r.random() < 0.12

    def fresh(self, stem):
        self.counter += 1
        return f'{stem}{self.counter}'

    def chance(self, p):
        return self.r.random() < p

    def pick(self, xs):
        return self.r.choice(xs)

    def weighted(self, table):
        total = sum(w for w, _ in table)
        n = self.r.uniform(0, total)
        for w, f in table:
            n -= w
            if n <= 0:
                return f
        return table[-1][1]

    def vars_of(self, env, t):
        return [v for v, vt in env if vt == t]

    # -- leaves

    def leaf(self, t, env):
        vs = self.vars_of(env, t)
        if vs and self.chance(0.65):
            return self.pick(vs)
        if t == 'int':
            return self.pick(EDGE) if self.chance(0.07) else self.pick(SMALL)
        if t == 'bool':
            return self.pick(['t', '()'])
        if t == 'str':
            return Str(self.pick(WORDS))
        if t == 'sym':
            return ['quote', self.pick(SYMS)]
        if t == 'list':
            return ['quote', [self.pick(SMALL) for _ in range(self.r.randrange(4))]]
        if t == 'float':
            return self.pick(FLOATS)
        if t == 'char':
            return self.pick(CHARS)
        return self.leaf(self.pick(['int', 'bool', 'str', 'sym', 'list']), env)

    def anytype(self):
        return self.pick(['int', 'int', 'int', 'bool', 'list', 'str', 'sym',
                          'float', 'float', 'char'])

    # -- expressions

    def expr(self, t, env, d):
        if d <= 0 or self.chance(0.12):
            return self.leaf(t, env)
        if self.chance(0.015):              # the wrong type on purpose
            t = self.anytype()
        if self.chance(0.30):
            return self.control(t, env, d - 1)
        calls = [h for h in self.helpers if h[2] == t]
        if calls and self.chance(0.15):
            name, params, _ = self.pick(calls)
            return [name] + [self.expr(p, env, d - 1) for p in params]
        return getattr(self, 'e_' + t)(env, d - 1)

    def args(self, t, env, d, lo, hi):
        return [self.expr(t, env, d) for _ in range(self.r.randrange(lo, hi + 1))]

    def e_int(self, env, d):
        e = lambda t='int': self.expr(t, env, d)
        table = [
            (6, lambda: [self.pick(['+', '*', '-'])] + self.args('int', env, d, 2, 3)),
            (1, lambda: [self.pick(['+', '*'])] + self.args('int', env, d, 0, 1)),
            (2, lambda: ['-', e()]),
            (3, lambda: [self.pick(['/', 'mod', 'remainder', 'quotient']), e(), e()]),
            (1, lambda: [self.pick(['1+', '1-', 'abs']), e()]),
            (1, lambda: [self.pick(['max', 'min', 'gcd'])] + self.args('int', env, d, 2, 3)),
            (1, lambda: [self.pick(['logand', 'logior', 'logxor']), e(), e()]),
            (1, lambda: ['ash', e(), self.pick([-64, -63, -2, -1, 0, 1, 2, 62, 63, 64])]),
            (1, lambda: ['expt', e(), self.pick([0, 1, 2, 3, 5, 31, 63])]),
            (2, lambda: ['length', e('list')]),
            (1, lambda: ['car', ['cons', e(), e('list')]]),
            (1, lambda: ['reduce', self.pick([['function', '+'], ['function', 'max']]),
                         e('list'), e()]),
            (1, lambda: ['string-length', e('str')]),
            (1, lambda: ['char-code', e('char')]),
            (1, lambda: [self.pick(['floor', 'ceiling', 'round', 'truncate']), e('float')]),
            (1, lambda: [self.pick(['+', '*']), e('char'), e()]),
        ]
        table.append((1, lambda: ['isqrt', e()]))
        table.append((1, lambda: ['lcm', e(), e()]))
        if self.kernels:
            table.append((8, lambda: self.kernel_call(env, d)))
        return self.weighted(table)()

    def kernel_call(self, env, d):
        name, arity, rec = self.pick(self.kernels)
        args = [self.expr('int', env, d) for _ in range(arity)]
        if rec:   # the first parameter is the recursion depth
            args[0] = Frozen(['mod', args[0], 8])
        if self.chance(0.04):   # a value outside the compiled signature
            args[-1] = self.leaf(self.pick(['str', 'sym', 'list', 'bool']), env)
        return [name] + args

    def e_bool(self, env, d):
        e = lambda t='int': self.expr(t, env, d)
        return self.weighted([
            (4, lambda: [self.pick(['<', '>', '<=', '>=', '=']), e(), e()]),
            (1, lambda: [self.pick(['eq', 'equal']), e('sym'), e('sym')]),
            (2, lambda: [self.pick(['eq', 'equal']), e(), e()]),
            (2, lambda: ['equal', e('list'), e('list')]),
            (1, lambda: ['eq', e('list'), e('list')]),
            (1, lambda: ['equal', e('str'), e('str')]),
            (1, lambda: [self.pick(['and', 'or'])] + self.args('bool', env, d, 0, 3)),
            (1, lambda: ['not', e('bool')]),
            (2, lambda: [self.pick(['null', 'atom', 'consp', 'numberp', 'symbolp', 'stringp',
                                    'listp', 'functionp']), e(self.anytype())]),
            (1, lambda: [self.pick(['zerop', 'evenp', 'oddp', 'plusp', 'minusp']), e()]),
            (2, lambda: [self.pick(['<', '>', '<=', '>=', '=']),
                         e(self.pick(['float', 'int'])), e('float')]),
            (1, lambda: [self.pick(['eq', 'equal']), e('float'), e(self.pick(['float', 'int']))]),
            (1, lambda: [self.pick(['eq', 'equal']), e('char'), e(self.pick(['char', 'int']))]),
            (1, lambda: [self.pick(['charp', 'floatp', 'fixp']), e(self.anytype())]),
            (1, lambda: ['member', e(), e('list')]),
        ])()

    def e_list(self, env, d):
        e = lambda t='int': self.expr(t, env, d)
        fn = lambda: self.function(env, d, 'int', 'int')
        return self.weighted([
            (3, lambda: ['list'] + self.args('int', env, d, 0, 4)),
            (2, lambda: ['cons', e(), e('list')]),
            (1, lambda: ['cdr', e('list')]),
            (2, lambda: ['append', e('list'), e('list')]),
            (1, lambda: ['reverse', e('list')]),
            (1, lambda: ['maplist', ['function', 'car'], e('list')]),
            (1, lambda: ['nthcdr', self.pick([0, 1, 3]), e('list')]),
            (1, lambda: ['subst', e(), e(), e('list')]),
            (2, lambda: ['mapcar', fn(), e('list')]),
            (1, lambda: ['filter', self.function(env, d, 'int', 'bool'), e('list')]),
            (1, lambda: ['sort', e('list'), self.pick([['function', '<'], ['function', '>']])]),
            (1, lambda: ['range', self.pick([0, 1, -2]), self.pick([0, 3, 5])]),
            (1, lambda: ['quasiquote', [['unquote', e()], self.pick(SYMS),
                                        ['unquote-splicing', e('list')]]]),
            (1, lambda: ['member', e(), e('list')]),
            (1, lambda: ['apply', ['function', 'list'], e(), e('list')]),
        ])()

    def e_str(self, env, d):
        e = lambda t='int': self.expr(t, env, d)
        return self.weighted([
            (3, lambda: ['concat'] + self.args('str', env, d, 0, 3)),
            (2, lambda: ['prin1-to-string', e(self.anytype())]),
            (2, lambda: ['princ-to-string', e(self.anytype())]),
            (1, lambda: ['substring', e('str'), self.pick([0, 1, 2]), self.pick([1, 2, 3])]),
            (1, lambda: [self.pick(['string-upcase', 'string-downcase']), e('str')]),
            (1, lambda: ['string-join', ['list', e('str'), e('str')], e('str')]),
        ])()

    def e_sym(self, env, d):
        return self.weighted([
            (3, lambda: ['quote', self.pick(SYMS)]),
            (1, lambda: ['intern', self.expr('str', env, d)]),
            (1, lambda: ['car', ['quote', [self.pick(SYMS), self.pick(SYMS)]]]),
        ])()

    def e_float(self, env, d):
        e = lambda t='float': self.expr(t, env, d)
        return self.weighted([
            (6, lambda: [self.pick(['+', '*', '-', '/']), e(), e(self.pick(['float', 'int']))]),
            (1, lambda: ['sqrt', e()]),
            (1, lambda: [self.pick(['abs', '-']), e()]),
            (1, lambda: [self.pick(['max', 'min']), e(), e()]),
            (1, lambda: ['float', e('int')]),
            (1, lambda: ['expt', e(), self.pick([-2, -1, 0, 2, 3])]),
        ])()

    def e_char(self, env, d):
        return self.weighted([
            (2, lambda: self.pick(CHARS)),
            (1, lambda: ['code-char', ['mod', self.expr('int', env, d), 128]]),
        ])()

    def function(self, env, d, arg, result):
        x = self.fresh('v')
        body = self.expr(result, env + [(x, arg)], d)
        return ['lambda', [x], body]

    # -- forms that have the type of one of their parts

    def control(self, t, env, d):
        e = lambda ty=t, en=env: self.expr(ty, en, d)
        b = lambda: self.expr('bool', env, d)

        def binding(head):
            names = [self.fresh('v') for _ in range(self.r.randrange(1, 3))]
            binds, inner = [], list(env)
            for n in names:
                ty = self.anytype()
                binds.append([n, self.expr(ty, inner if head == 'let*' else env, d)])
                inner.append((n, ty))
            body = e(t, inner)
            if self.chance(0.3):   # assignment to a local, or to a captured one
                n = self.pick(names)
                ty = dict(inner)[n]
                body = ['progn', ['setq', n, self.expr(ty, inner, d)], body]
            return [head, binds, body]

        def closure():
            x, n = self.fresh('v'), self.fresh('v')
            body = e(t, env + [(n, 'int'), (x, 'int')])
            make = ['let', [[n, self.expr('int', env, d)]], ['lambda', [x], body]]
            return ['funcall', make, self.expr('int', env, d)]

        def loop():
            acc, i = self.fresh('v'), self.fresh('v')
            inner = env + [(i, 'int'), (acc, t)]
            step = ['setq', acc, e(t, inner)]
            return ['let', [[acc, e()]],
                    ['for', Frozen([i, 0, self.r.randrange(4)]), step], acc]

        def dolist():
            acc, i = self.fresh('v'), self.fresh('v')
            step = ['setq', acc, e(t, env + [(i, 'int'), (acc, t)])]
            return ['let', [[acc, e()]],
                    ['dolist', [i, self.expr('list', env, d)], step], acc]

        def error_form():
            return self.pick([
                lambda: ['error', Str(self.pick(WORDS))],
                lambda: ['car', self.expr('int', env, d)],
                lambda: ['/', self.expr('int', env, d), 0],
                lambda: [self.pick(['unbound-fn', 'unbound-var-call'])],
                lambda: self.pick(['no-such-var']),
            ])()

        def handler():
            body = error_form() if self.chance(0.5) else e()
            c = self.fresh('c')
            return self.pick([
                lambda: ['handler-case', body, ['error', [c], e()]],
                lambda: ['car', ['cons', ['errorset', ['quote', self.expr(t, [], d)]], e()]],
                lambda: ['handler-case', ['unwind-protect', body, e(self.anytype())],
                         ['error', [c], e()]],
                lambda: ['ignore-errors', body],
            ])()

        def exits():
            tag = self.fresh('tag')
            val = e()
            body = ['if', b(), ['return-from', tag, e()], val]
            return self.pick([
                lambda: ['block', tag, body],
                lambda: ['catch', ['quote', tag], ['if', b(), ['throw', ['quote', tag], e()], val]],
                lambda: ['prog', [], ['if', b(), ['return', e()]], ['return', val]],
            ])()

        def table_ops():
            h = self.fresh('h')
            k = lambda: self.pick([1, 2, Str('k'), ['quote', 'k']])
            val = e()
            key = k()
            return ['let', [[h, ['make-hash-table']]],
                    ['sethash', h, key, val], ['sethash', h, k(), e()],
                    ['gethash', h, key]]

        def array_ops():
            a = self.fresh('a')
            return ['let', [[a, ['make-array', 3]]],
                    ['aset', a, self.r.randrange(3), e()],
                    ['aref', a, self.pick([0, 1, 2, 3, -1])]]

        def literal_array():
            val = e()
            a = self.fresh('a')
            elem = self.pick(['int64', 'float64'])
            et = 'int' if elem == 'int64' else 'float'
            i = self.r.randrange(3)
            return self.pick([
                lambda: ['let', [[a, ['typed-array', 3, ['quote', elem]]]],
                         ['store', a, i, self.expr(et, env, d)],
                         ['progn', ['prin1-to-string', ['fetch', a, i]], val]],
                lambda: ['car', ['list', val, ['prin1-to-string', ['quote', '#(1 2.5 "s" x)']]]],
                lambda: ['car', ['list', val, ['equal', '#S(P 1 "x")', '#S(Q 1 "x")']]],
            ])()

        def record_ops():
            if not self.records:
                return ['when', b(), e()]
            name, fields = self.pick(self.records)
            r = self.fresh('r')
            make = ['make-' + name] + [self.expr('int', env, d) for _ in fields]
            field = self.pick(fields)
            read = self.pick([
                lambda: [name + '-' + field, r],
                lambda: ['record-ref', r, ['quote', field]],
                lambda: ['record-ref', ['record-with', r, ['quote', field],
                                        self.expr('int', env, d)], ['quote', field]],
                lambda: ['prin1-to-string', r],
                lambda: [name + '-p', r],
                lambda: ['equal', r, make],
            ])()
            return ['let', [[r, make]], ['car', ['list', e(), read]]]

        def rebind():
            if not self.dynamic:
                return ['when', b(), e()]
            g, f = self.dynamic
            read = ['list', [f], g]
            body = self.pick([
                lambda: read,
                lambda: ['progn', ['setq', g, self.expr('int', env, d)], read],
                lambda: ['handler-case', ['progn', ['error', Str('x')], 0], ['error', ['c'], read]],
            ])()
            return ['let', [[g, self.expr('int', env, d)]],
                    ['car', ['list', e(), ['prin1-to-string', body]]]]

        def multi():
            clauses = [[b(), e()] for _ in range(self.r.randrange(1, 3))]
            if self.chance(0.7):
                clauses.append(['t', e()])
            return ['cond'] + clauses

        def case():
            k = self.expr('int', env, d)
            return ['case', ['mod', k, 4], [0, e()], [[1, 2], e()], ['t', e()]]

        def macro_use():
            if not self.macros:
                return ['when', b(), e()]
            name = self.pick(self.macros)
            return [name, e(), e()]

        def output():
            op = self.pick(['princ', 'prin1', 'print'])
            return ['progn', [op, self.expr(self.anytype(), env, d)], ['terpri'], e()]

        table = [
            (5, lambda: ['if', b(), e(), e()]),
            (2, multi),
            (1, case),
            (3, lambda: binding('let')),
            (2, lambda: binding('let*')),
            (3, closure),
            (1, loop),
            (1, dolist),
            (3, handler),
            (2, exits),
            (1, table_ops),
            (1, array_ops),
            (2, macro_use),
            (1, literal_array),
            (1, record_ops),
            (1.5, rebind),
            (1, lambda: ['progn', e(self.anytype()), e()]),
            (0.3, error_form),
        ]
        if self.output:
            table.append((5, output))
        return self.weighted(table)()

    # -- definitions

    def kernel(self):
        """An integer function the JIT can type: arithmetic, comparisons, IF,
        LET, and calls to earlier ones; optionally recursive."""
        name = self.fresh('k')
        rec = self.chance(0.4)
        arity = self.r.randrange(1, 4) if not rec else self.r.randrange(2, 4)
        params = ['n', 'a', 'b'][:arity] if rec else ['a', 'b', 'c'][:arity]

        def num(vs, d):
            if d <= 0 or self.chance(0.2):
                return self.pick(vs) if self.chance(0.7) else (
                    self.pick(EDGE) if self.chance(0.1) else self.pick(SMALL))
            d -= 1
            table = [
                (6, lambda: [self.pick(['+', '-', '*']), num(vs, d), num(vs, d)]),
                (2, lambda: [self.pick(['/', 'mod', 'remainder', 'quotient']),
                             num(vs, d), num(vs, d)]),
                (1, lambda: [self.pick(['1+', '1-', '-', 'abs']), num(vs, d)]),
                (1, lambda: [self.pick(['logand', 'logior', 'logxor', 'max', 'min']),
                             num(vs, d), num(vs, d)]),
                (1, lambda: ['ash', num(vs, d), self.pick([-63, -1, 1, 3, 63, 64])]),
                (3, lambda: ['if', test(vs, d), num(vs, d), num(vs, d)]),
                (1, lambda: ['cond', [test(vs, d), num(vs, d)], ['t', num(vs, d)]]),
                (2, lambda: let(vs, d)),
                # Never the recursion counter: it must reach 0.
                (1, lambda: ['progn', ['setq', self.pick(params[1:] if rec else params),
                                       num(vs, d)], num(vs, d)]),
            ]
            plain = [k for k in self.kernels if not k[2]]
            if plain:
                def call():
                    k = self.pick(plain)
                    return [k[0]] + [num(vs, d) for _ in range(k[1])]
                table.append((3, call))
            return self.weighted(table)()

        def test(vs, d):
            t = [self.pick(['<', '>', '<=', '>=', '=']), num(vs, d), num(vs, d)]
            if self.chance(0.2):
                t = [self.pick(['and', 'or']), t,
                     [self.pick(['<', '=']), num(vs, d), num(vs, d)]]
            return t

        def let(vs, d):
            x = self.fresh('x')
            return [self.pick(['let', 'let*']), [[x, num(vs, d)]], num(vs + [x], d)]

        # Every parameter is used as a number: an unused one leaves its type
        # open and the function uncompiled.
        def using(x):
            return ['+', x] + params

        if not rec:
            body = using(num(params, 3))
        else:
            rest = [num(params, 2) for _ in params[1:]]
            again = Frozen([name, Frozen(['-', 'n', 1])] + rest)
            if self.chance(0.5):   # tail call
                step = again
            else:
                step = [self.pick(['+', '-', '*', 'logxor']), num(params, 2), again]
            body = Frozen(['if', Frozen(['<', 'n', 1]), using(num(params[1:], 2)), step])
        head = 'defun*' if 'defun-star' in self.features and self.chance(0.3) else 'defun'
        self.kernels.append((name, arity, rec))
        return [head, name, params, body]

    def float_kernel(self):
        name = self.fresh('h')
        params = ['a', 'b'][:self.r.randrange(1, 3)]

        def num(d):
            if d <= 0 or self.chance(0.2):
                return self.pick(params) if self.chance(0.7) else self.pick(FLOATS)
            d -= 1
            return self.weighted([
                (5, lambda: [self.pick(['+', '-', '*', '/']), num(d), num(d)]),
                (1, lambda: [self.pick(['abs', '-', 'sqrt']), num(d)]),
                (1, lambda: ['if', [self.pick(['<', '>', '<=', '=']), num(d), num(d)],
                             num(d), num(d)]),
                (1, lambda: ['+', num(d), self.pick(FLOATS)]),
            ])()

        body = ['+', num(3), self.pick(FLOATS)]
        self.helpers.append((name, ['float'] * len(params), 'float'))
        return ['defun', name, params, body]

    def helper(self):
        name = self.fresh('f')
        types = [self.anytype() for _ in range(self.r.randrange(0, 3))]
        params = [self.fresh('p') for _ in types]
        result = self.anytype()
        env = list(zip(params, types))
        if params and self.chance(0.15):   # &optional / &rest
            kw = self.pick(['&optional', '&rest'])
            body = self.expr(result, env[:-1], 3)
            form = ['defun', name, params[:-1] + [kw, params[-1]], body]
        else:
            form = ['defun', name, params, self.expr(result, env, 3)]
        self.helpers.append((name, types, result))
        return form

    def macro(self):
        name = self.fresh('m')
        self.macros.append(name)
        kind = self.pick(['swap', 'first', 'twice', 'fexpr', 'vau'])
        if kind == 'swap':
            body = ['quasiquote', ['list', ['unquote', 'b'], ['unquote', 'a']]]
            return ['defmacro', name, ['a', 'b'], ['list', ['quote', 'car'], body]]
        if kind == 'first':
            return ['defmacro', name, ['a', 'b'],
                    ['quasiquote', ['if', 't', ['unquote', 'a'], ['unquote', 'b']]]]
        if kind == 'twice':
            return ['defmacro', name, ['a', 'b'],
                    ['quasiquote', ['progn', ['unquote', 'a'], ['unquote', 'a']]]]
        if kind == 'fexpr':
            return ['defexpr', name, ['x', 'env'], ['eval', ['car', ['cdr', 'x']], 'env']]
        return ['def', name, ['vau', ['ops', 'e'], ['eval', ['car', 'ops'], 'e']]]

    def program(self):
        forms = []
        for _ in range(self.r.randrange(0, 3)):
            forms.append(self.macro() if self.chance(0.3) else self.helper())
        for _ in range(self.r.randrange(0, 4)):
            forms.append(self.kernel())
        if self.chance(0.2):
            forms.append(self.float_kernel())
        if self.chance(0.12):
            name = self.fresh('rec')
            fields = ['fa', 'fb'][:self.r.randrange(1, 3)]
            self.records.append((name, fields))
            forms.append(['defrecord', name] + [[f, 'int64'] for f in fields])
        globals_ = []
        if self.chance(0.12):   # a dynamic variable and a function that reads it
            g, f = '*g*', self.fresh('f')
            forms.append(['defdynamic', g, self.r.randrange(10)])
            forms.append(['defun', f, [], g])
            self.helpers.append((f, [], 'int'))
            globals_.append((g, 'int'))
            self.dynamic = (g, f)
        elif self.chance(0.25):
            g = self.fresh('g')
            forms.append(['def', g, self.expr('int', [], 2)])
            globals_.append((g, 'int'))
        probes = []
        for _ in range(self.r.randrange(1, 5)):
            t = self.anytype()
            p = self.expr(t, globals_, 4)
            if self.kernels and self.chance(0.6):
                p = self.kernel_call(globals_, 2)
            probes.append(['handler-case', p, ['error', ['c'], ['quote', 'err']]])
        if self.chance(0.08):
            probes.append(['flag-set-p', ['quote', 'overflow']])
        forms.append(['list'] + probes)
        return forms



def generate(seed, features):
    return Gen(seed, features).program()


# ---------------------------------------------------------------------------
# Engines


class Engines:
    def __init__(self, args, tmp):
        self.rust, self.lean, self.tmp = args.rust, args.bin, tmp
        self.world = run_skin.read_world() + args.inject
        self.timeout = args.timeout
        self.jobs = args.jobs
        self.n = 0
        self.pool = ThreadPoolExecutor(max_workers=args.jobs)

    def write(self, text):
        self.n += 1
        path = os.path.join(self.tmp, f'p{self.n}.lisp')
        with open(path, 'w') as f:
            f.write(text)
        return path

    def rust_run(self, path):
        out, rc, err = run_skin.run([self.rust, '--sandbox', path], self.timeout)
        return out.decode('utf-8', 'replace'), rc, err

    def lean_full(self, path):
        out, rc, err = run_skin.run([self.lean, '--run', *self.world, path], self.timeout + 30)
        return out.decode('utf-8', 'replace'), rc, err

    def lean_each(self, paths):
        """Results of a few programs from one loaded world, or None when the
        process dies or runs out of time: then each runs on its own."""
        out, rc, err = run_skin.run([self.lean, '--run', *self.world, '--each', *paths],
                                    30 + self.timeout + len(paths))
        got = out.decode('utf-8', 'replace').split('\x1e')[:-1]
        why = err.split('\x1e')[:-1]
        if rc != 0 or not len(got) == len(why) == len(paths):
            return None
        return [('', 1, 'Error: ' + w) if g == 'ERROR' else (g, 0, '')
                for g, w in zip(got, why)]

    def run_all(self, programs):
        """[{engine: (stdout, status, stderr)}] for each program."""
        plain = [self.write(source(p)) for p in programs]
        interp = [self.write(source(p, interp=True)) for p in programs]
        batch = [i for i, p in enumerate(programs) if not writes_output(p)]
        alone = [i for i, p in enumerate(programs) if writes_output(p)]
        size = max(1, min(BATCH, -(-len(batch) // self.jobs)))
        chunks = [batch[i:i + size] for i in range(0, len(batch), size)]
        lean_batches = [self.pool.submit(self.lean_each, [plain[i] for i in c]) for c in chunks]
        lean_alone = [(i, self.pool.submit(self.lean_full, plain[i])) for i in alone]
        jit = self.pool.map(self.rust_run, plain)
        slow = self.pool.map(self.rust_run, interp)
        results = [{'jit': j, 'interp': s} for j, s in zip(jit, slow)]
        for chunk, f in zip(chunks, lean_batches):
            done = f.result()
            if done is None:
                done = self.pool.map(self.lean_full, [plain[i] for i in chunk])
                batch = [i for i in batch if i not in chunk]
            for i, r in zip(chunk, done):
                results[i]['lean'] = r
        for i, f in lean_alone:
            results[i]['lean'] = f.result()
        # A program that writes nothing has its value as its whole output, so
        # --each is exact for it, except that a failure has no partial output.
        for i in batch:
            out, rc, err = results[i]['lean']
            if rc == 1 and results[i]['jit'][1] == 1:
                results[i]['lean'] = (results[i]['jit'][0], rc, err)
        return results


def differs(a, b):
    return a[1] != b[1] or a[0] != b[0]


def kind(status):
    return {0: 'value', 1: 'error', 'timeout': 'timeout'}.get(status, 'crash')


def message(err):
    """The class of an error message: names and numbers blanked."""
    m = re.search(r'Error: (.*)', err)
    if not m:
        return ''
    text = re.sub(r'\([^()]*\.lisp[^()]*\)$', '', m.group(1))
    text = re.sub(r'\S*p\d+\.lisp:\d+:\d+: ', '', text)
    return re.sub(r'"[^"]*"|-?\d+', '_', text)[:60]


def lacks(res):
    """Lean's reason, when it failed for want of a feature that the failure
    of Rust, if any, does not share."""
    reason = message(res['lean'][2]).strip()
    m = re.match(r'(unbound variable: |Function not found: |core error: )(.*)', reason, re.I)
    if res['lean'][1] != 1 or not m or m.group(2).startswith('malformed'):
        return None
    if m.group(1) != 'core error: ' and m.group(2).lower() in res['interp'][2].lower():
        return None
    return reason


def limited(r):
    """The engine ran out of a resource: time, or a documented depth limit."""
    return r[1] == 'timeout' or (r[1] == 1 and re.search(r'recursion limit|step limit', r[2])
                                 is not None)


def signature(res):
    """None when the engines agree, else how they differ."""
    interp, jit, lean = res['interp'], res['jit'], res['lean']
    sig = []
    for name, a, b in (('interp/jit', interp, jit), ('rust/lean', interp, lean)):
        ka, kb = kind(a[1]), kind(b[1])
        if name == 'interp/jit':
            # A compiled function that hangs or dies where the interpreter
            # finishes is a finding. The two have their own depth limits.
            if (limited(a) and limited(b)) or any(limited(r) and r[1] == 1 for r in (a, b)):
                continue
        elif limited(a) or limited(b):
            continue   # Lean has no depth limit and is slow
        missing = lacks(res) if name == 'rust/lean' else None
        if 'crash' in (ka, kb) or missing or differs(a, b):
            msg = message(b[2]) if kb == 'error' else (message(a[2]) if ka == 'error' else '')
            sig.append((name, ka, kb, missing or msg))
    return tuple(sig) or None


def inconclusive(res):
    """A resource limit stopped the comparison, and nothing else differs."""
    return signature(res) is None and any(limited(r) for r in res.values())


# ---------------------------------------------------------------------------
# Shrinking


def size(x):
    if isinstance(x, list):
        return 1 + sum(size(y) for y in x)
    if isinstance(x, int):
        return 1 + min(abs(x).bit_length(), 64) / 100
    return 1 + len(x) / 100


def edits(x):
    """Smaller trees, one edit away from x."""
    if isinstance(x, Frozen):
        return
    if isinstance(x, list):
        for y in x:                                  # a part for the whole
            if isinstance(y, list):
                yield y
        for i in range(len(x)):                      # drop an element
            yield x[:i] + x[i + 1:]
        if x:
            for atom in (0, 't', []):
                yield atom
        for i, y in enumerate(x):                    # edit an element
            for z in edits(y):
                yield x[:i] + [z] + x[i + 1:]
    elif isinstance(x, Str):
        if x:
            yield Str('')
            yield Str(x[:len(x) // 2])
    elif isinstance(x, int):
        for y in (0, 1, -1, x // 2):
            if abs(y) < abs(x):
                yield y


def wellformed(x):
    """Whether the special forms of x keep their shape, so that shrinking does
    not wander from a difference in semantics to one in the treatment of
    malformed syntax."""
    if not isinstance(x, list) or not x:
        return True
    head = x[0] if isinstance(x[0], str) else None
    if head in ('quote', 'quasiquote'):
        return len(x) == 2
    args = x[1:]

    def params(p):
        return isinstance(p, list) and all(isinstance(n, str) for n in p)

    def binds(b):
        return isinstance(b, list) and all(
            isinstance(v, list) and len(v) == 2 and isinstance(v[0], str) for v in b)

    ok = True
    if head in ('defun', 'defun*', 'defmacro', 'defexpr'):
        ok = len(args) >= 3 and isinstance(args[0], str) and params(args[1])
    elif head in ('lambda', 'vau'):
        ok = len(args) >= 2 and params(args[0])
    elif head in ('let', 'let*'):
        ok = len(args) >= 2 and binds(args[0])
    elif head == 'cond':
        ok = all(isinstance(c, list) and c for c in args)
    elif head == 'case':
        ok = len(args) >= 2 and all(isinstance(c, list) and len(c) >= 2 for c in args[1:])
    elif head == 'handler-case':
        ok = len(args) >= 2 and all(
            isinstance(c, list) and len(c) >= 3 and isinstance(c[0], str) and params(c[1])
            for c in args[1:])
    elif head == 'if':
        ok = len(args) in (2, 3)
    elif head == 'setq':
        ok = len(args) == 2 and isinstance(args[0], str)
    elif head in ('def', 'defdynamic'):
        ok = len(args) == 2 and isinstance(args[0], str)
    elif head in ('for', 'dolist'):
        ok = len(args) >= 2 and isinstance(args[0], list) and len(args[0]) >= 2
    elif head in ('block', 'return-from', 'catch', 'throw'):
        ok = len(args) >= 2
    elif head == 'progn':
        ok = len(args) >= 1
    return ok and all(wellformed(y) for y in x)


def candidates(forms):
    seen = {source(forms)}
    found = []
    pieces = [forms[:i] + forms[i + 1:] for i in range(len(forms))]
    for i, f in enumerate(forms):
        pieces.extend(forms[:i] + [g] + forms[i + 1:] for g in edits(f))
    for c in pieces:
        if c and size(c) < size(forms) and all(map(wellformed, c)):
            text = source(c)
            if text not in seen:
                seen.add(text)
                found.append(c)
    found.sort(key=size)
    return found


def shrink(engines, forms, want, budget):
    """Greedy: the smallest candidate that still differs in the same way."""
    tried = 0
    batch = 8 * engines.jobs
    while tried < budget:
        todo = candidates(forms)
        better = None
        for start in range(0, len(todo), batch):
            chunk = todo[start:start + batch]
            tried += len(chunk)
            for c, res in zip(chunk, engines.run_all(chunk)):
                if signature(res) == want:
                    better = c
                    break
            if better is not None or tried >= budget:
                break
        if better is None:
            break
        forms = better
    return forms


# ---------------------------------------------------------------------------
# Report


def head_names(forms):
    text = ' '.join(map(render, forms))
    return ' '.join(sorted(set(re.findall(r'\(([^\s()"\'`,]+)', text))))


def conformance_case(cid, forms, expect):
    def esc(s):
        return s.replace('\\', '\\\\').replace('"', '\\"').replace('\n', ' ')
    text = ' '.join(map(render, forms))
    return f'(case "{cid}" "differential" "{esc(text)}" "{esc(expect)}")\n'


def describe(res):
    lines = []
    for name in ('interp', 'jit', 'lean'):
        out, rc, err = res[name]
        first = err.strip().splitlines()[0][:200] if err.strip() else ''
        lines.append(f';; {name:6} exit {rc}: {out[:300]!r} {first}'.rstrip())
    return '\n'.join(lines) + '\n'


def header(seed, args):
    return f';; seed {seed}, features {",".join(sorted(args.features)) or "core"}\n'


def report(out_dir, seed, forms, res, sig, args, n):
    flaky = '' if signature(res) == sig else ';; FLAKY: did not repeat\n'
    text = (header(seed, args) + flaky
            + describe(res) + source(forms))
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, f'{n:03}-seed{seed}.lisp'), 'w') as f:
        f.write(text)
    interp = res['interp']
    # A case only where the expected result is not itself in question.
    if (not flaky and not writes_output(forms) and interp[1] in (0, 1)
            and not differs(interp, res['jit'])):
        expect = interp[0] if interp[1] == 0 else 'ERROR'
        with open(os.path.join(out_dir, 'cases.lisp'), 'a') as f:
            f.write(conformance_case(f'diff/seed-{seed}', forms, expect))
    print(f'\n--- disagreement {n}: seed {seed}: '
          + '; '.join(f'{a} {b}->{c} {m}' for a, b, c, m in sig) + (' FLAKY' if flaky else ''))
    print(describe(res) + source(forms), end='', flush=True)


def fuzz(engines, args):
    """-> (number of disagreements, distinct groups, counts)."""
    groups = {}
    counts = {'agree': 0, 'differ': 0, 'inconclusive': 0, 'error-everywhere': 0}
    step = 200
    raw = os.path.join(args.out, 'raw')   # every differing program, as found
    os.makedirs(raw, exist_ok=True)
    if os.path.exists(os.path.join(args.out, 'cases.lisp')):
        os.remove(os.path.join(args.out, 'cases.lisp'))
    for first in range(args.seed, args.seed + args.count, step):
        seeds = list(range(first, min(first + step, args.seed + args.count)))
        programs = [generate(s, args.features) for s in seeds]
        for s, p, res in zip(seeds, programs, engines.run_all(programs)):
            sig = signature(res)
            if inconclusive(res):
                counts['inconclusive'] += 1
                why = ' '.join(f'{k}:{kind(r[1])}:{message(r[2])}' for k, r in res.items())
                print(f'inconclusive: seed {s}: {why}', file=sys.stderr, flush=True)
            elif sig is None:
                counts['agree'] += 1
                counts['error-everywhere'] += res['jit'][1] != 0
            else:
                counts['differ'] += 1
                # Group before shrinking, to shrink only a few of each.
                groups.setdefault(sig, []).append((s, p))
                with open(os.path.join(raw, f'seed{s}.lisp'), 'w') as f:
                    f.write(header(s, args) + describe(res) + source(p))
        print(f'[{seeds[-1] - args.seed + 1}/{args.count}] '
              + ' '.join(f'{k}={v}' for k, v in counts.items()), file=sys.stderr, flush=True)

    n = 0
    distinct = {}
    for sig, found in sorted(groups.items(), key=lambda g: -len(g[1])):
        for s, p in sorted(found, key=lambda x: size(x[1]))[:args.per_group]:
            if n >= args.max_reports:
                break
            small = shrink(engines, p, sig, args.budget)
            # The same shrunk shape is one finding.
            key = (sig, head_names(small))
            if key in distinct:
                distinct[key] += 1
                continue
            distinct[key] = 1
            n += 1
            report(args.out, s, small, engines.run_all([small])[0], sig, args, n)
    return counts, groups, n


def self_test(args, tmp):
    """Lean's MOD is made wrong for a negative divisor; the tool must find
    that and shrink it to a call of MOD."""
    fault = os.path.join(tmp, 'fault.lisp')
    with open(fault, 'w') as f:
        f.write('(def $k-mod mod)\n'
                '(def mod (lambda (a b) (if (< b 0) (+ 1 ($k-mod a b)) ($k-mod a b))))\n')
    args.inject = [fault]
    args.out = os.path.join(tmp, 'out')
    engines = Engines(args, tmp)
    planted = ['list', ['+', 1, ['car', ['list', ['mod', 7, -3], 2]]], ['length', ['quote', [1, 2]]]]
    res = engines.run_all([[['def', 'g', 4], planted]])[0]
    sig = signature(res)
    if sig is None:
        sys.exit('self-test: the planted fault was not seen')
    small = shrink(engines, [['def', 'g', 4], planted], sig, args.budget)
    text = source(small)
    if 'mod' not in text or size(small) > 8:
        sys.exit(f'self-test: not shrunk to a small call of mod: {text}')
    print(f'self-test: fault found and shrunk to {text.strip()}')
    # And the generator reaches it without help.
    hits = 0
    for first in range(0, 600, 200):
        programs = [generate(s, args.features) for s in range(first, first + 200)]
        for p, r in zip(programs, engines.run_all(programs)):
            hits += bool(signature(r)) and 'mod' in source(p) and not inconclusive(r)
    if not hits:
        sys.exit('self-test: no generated program reached the planted fault')
    print(f'self-test: {hits} of 600 generated programs differ and use mod')


def main():
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--bin', default=os.path.join(ROOT, 'lean/.lake/build/bin/lamedh-core-ref'))
    ap.add_argument('--rust', default=os.path.join(ROOT, 'target/release/lamedh'))
    ap.add_argument('--seed', type=int, default=0)
    ap.add_argument('--count', type=int, default=1000)
    ap.add_argument('--with', dest='features', default='',
                    help='optional groups, comma-separated: ' + ', '.join(OPTIONAL))
    ap.add_argument('--out', default='diff-skin-out')
    ap.add_argument('--jobs', type=int, default=os.cpu_count() or 1)
    ap.add_argument('--timeout', type=int, default=20, help='seconds per program')
    ap.add_argument('--per-group', type=int, default=8, help='programs shrunk per kind of difference')
    ap.add_argument('--max-reports', type=int, default=40)
    ap.add_argument('--budget', type=int, default=1500, help='candidates per shrink')
    ap.add_argument('--inject', action='append', default=[],
                    help='a file loaded after the Lean world only')
    ap.add_argument('--show', type=int, help='print the program of a seed and exit')
    ap.add_argument('--self-test', action='store_true')
    args = ap.parse_args()
    if args.seed < 0:   # Random(-n) is Random(n)
        sys.exit('--seed must not be negative')
    args.features = {f for f in args.features.split(',') if f}
    unknown = args.features - set(OPTIONAL)
    if unknown:
        sys.exit(f'unknown feature group: {", ".join(sorted(unknown))}')
    if args.show is not None:
        print(source(generate(args.show, args.features)), end='')
        return
    args.bin, args.rust = os.path.abspath(args.bin), os.path.abspath(args.rust)
    args.inject = [os.path.abspath(f) for f in args.inject]
    for b, how in ((args.bin, '(cd lean && lake build)'), (args.rust, 'cargo build --release')):
        if not os.path.exists(b):
            sys.exit(f'{b} not found; run: {how}')

    with tempfile.TemporaryDirectory() as tmp:
        if args.self_test:
            self_test(args, tmp)
            return
        engines = Engines(args, tmp)
        counts, groups, n = fuzz(engines, args)
    print('\n' + ', '.join(f'{v} {k}' for k, v in counts.items()))
    print(f'{len(groups)} kinds of difference, {n} reported'
          + (f' under {args.out}' if n else ''))
    for sig, found in sorted(groups.items(), key=lambda g: -len(g[1])):
        desc = '; '.join(f'{a} {b}->{c} {m}' for a, b, c, m in sig)
        print(f'{len(found):6}  {desc}  (seeds {" ".join(str(s) for s, _ in found[:12])})')
    sys.exit(1 if groups else 0)


if __name__ == '__main__':
    main()
