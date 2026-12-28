#!/usr/bin/env python3
"""API parity between discord.py and this crate. See README.md in this folder.

Usage: python -I parity/parity.py {extract,link,check,report} [options]
"""

from __future__ import annotations

import argparse
import ast
import builtins
import json
import os
import re
import sys
import tomllib
from collections import Counter, defaultdict
from functools import cache
from pathlib import Path

NAMESPACES = (
    'discord',
    'discord.abc',
    'discord.utils',
    'discord.opus',
    'discord.app_commands',
    'discord.app_commands.checks',
    'discord.ui',
    'discord.ext.commands',
    'discord.ext.tasks',
)
PROPERTY_DECORATORS = {
    'property',
    'cached_property',
    'cached_slot_property',
    'classproperty',
    'flag_value',
    'alias_flag_value',
    'make_permission_alias',
}
# Public API that the code neither exports nor describes in a docstring. The first two are documented in
# docs/api.rst, which is not in the PyPI archive; ThreadWithMessage is what ForumChannel.create_thread returns.
UNEXPORTED = {
    'discord.BulkBanResult': ('discord.guild', 'BulkBanResult'),
    'discord.VoiceChannelEffectAnimation': ('discord.channel', 'VoiceChannelEffectAnimation'),
    'discord.ThreadWithMessage': ('discord.channel', 'ThreadWithMessage'),
}
DOCS_ONLY_ATTRIBUTES = {
    ('discord.audit_logs', 'AuditLogChanges'): 'before after',
    ('discord.audit_logs', 'AuditLogDiff'): (
        'afk_timeout app_command_permissions archived auto_archive_duration available bitrate code color deaf '
        'default_auto_archive_duration description enable_emoticons enabled expire_behaviour expire_grace_period hoist '
        'in_onboarding invitable locked max_age max_uses mentionable mute name nick nsfw position '
        'premium_progress_bar_enabled prune_delete_days required roles rtc_region secondary_colour single_select '
        'temporary tertiary_colour title topic trigger unicode_emoji user_limit uses vanity_url_code volume '
        'widget_enabled'
    ),
}
MEMBER_KINDS = ('method', 'property', 'attribute', 'enum member')
STATUSES = ('done', 'renamed', 'not_applicable', 'missing')
KEYWORDS = set(
    # Rust, including reserved words, then Python.
    'abstract as async await become box break const continue crate do dyn else enum extern false final fn for gen if '
    'impl in let loop macro match mod move mut override priv pub ref return self static struct super trait true try '
    'type typeof unsafe unsized use virtual where while yield '
    'and assert class def del elif except finally from global import is lambda nonlocal not or pass raise with'.split()
)


class ParityError(Exception):
    """A mistake in the inputs that a person has to fix."""


# --------------------------------------------------------------------------------------------------
# Python side: read the discord.py source with `ast`. It is never imported.
# --------------------------------------------------------------------------------------------------


class Module:
    """The top-level names of one source file."""

    def __init__(self, name: str, path: Path, source_root: Path):
        self.name = name
        self.is_package = path.name == '__init__.py'
        self.rel = path.relative_to(source_root.parent).as_posix()
        self.tree = ast.parse(path.read_text(encoding='utf-8'))
        self.defs: dict[str, ast.AST] = {}
        self.typing_only: set[str] = set()
        self.imports: dict[str, str] = {}
        self.reexports: set[str] = set()
        self.stars: list[str] = []
        self.all: list[str] | None = None
        self._scan(self.tree.body, typing=False)

    def _define(self, name: str, node: ast.AST, typing: bool) -> None:
        if typing and name in self.defs:
            return
        self.defs[name] = node
        (self.typing_only.add if typing else self.typing_only.discard)(name)

    def _absolute(self, node: ast.ImportFrom) -> str:
        if not node.level:
            return node.module or ''
        base = self.name.split('.')
        base = base[: len(base) - node.level + self.is_package]
        return '.'.join(base + ([node.module] if node.module else []))

    def _scan(self, body: list[ast.stmt], typing: bool) -> None:
        for node in body:
            if isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
                self._define(node.name, node, typing)
            elif isinstance(node, ast.Assign):
                for target in node.targets:
                    if isinstance(target, ast.Name):
                        if target.id == '__all__':
                            self.all = list(ast.literal_eval(node.value))
                        else:
                            self._define(target.id, node, typing)
            elif isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name) and node.value:
                self._define(node.target.id, node, typing)
            elif isinstance(node, ast.Delete):
                for target in node.targets:
                    self.defs.pop(ast.unparse(target), None)
            elif isinstance(node, ast.Import):
                for alias in node.names:
                    self.imports[alias.asname or alias.name.split('.')[0]] = (
                        alias.name if alias.asname else alias.name.split('.')[0]
                    )
            elif isinstance(node, ast.ImportFrom):
                source = self._absolute(node)
                for alias in node.names:
                    if alias.name == '*':
                        self.stars.append(source)
                        continue
                    self.imports[alias.asname or alias.name] = f'{source}.{alias.name}'
                    if alias.asname == alias.name and not typing:
                        self.reexports.add(alias.name)
            elif isinstance(node, ast.If):
                test = ast.unparse(node.test)
                self._scan(node.body, typing or test == 'TYPE_CHECKING')
                self._scan(node.orelse, typing or test == 'not TYPE_CHECKING')
            elif isinstance(node, ast.Try):
                for part in (node.body, *(h.body for h in node.handlers), node.orelse, node.finalbody):
                    self._scan(part, typing)


def is_public(name: str) -> bool:
    return not name.startswith('_')


def documented_attributes(node: ast.ClassDef):
    """Yield (name, line) for each entry in the numpydoc "Attributes" section of a class docstring."""
    if not node.body or not isinstance(node.body[0], ast.Expr) or not isinstance(node.body[0].value, ast.Constant):
        return
    doc = node.body[0].value
    if not isinstance(doc.value, str):
        return
    lines = doc.value.expandtabs().split('\n')

    def underlined(i: int) -> bool:
        return i + 1 < len(lines) and re.fullmatch(r'\s*-{3,}\s*', lines[i + 1]) is not None

    for start, header in enumerate(lines):
        if header.strip() != 'Attributes' or not underlined(start):
            continue
        indent = len(header) - len(header.lstrip())
        for i in range(start + 2, len(lines)):
            text = lines[i].strip()
            here = len(lines[i]) - len(lines[i].lstrip())
            if not text or here > indent or text.startswith('..'):
                continue
            if here < indent or underlined(i):
                break
            for name in text.split(':', 1)[0].split(','):
                name = name.strip(' `*')
                if name.isidentifier() and is_public(name):
                    yield name, doc.lineno + i


class Source:
    """The whole discord.py package, with name resolution and inheritance."""

    def __init__(self, root: Path):
        self.modules: dict[str, Module] = {}
        for path in sorted(root.rglob('*.py')):
            parts = path.relative_to(root.parent).with_suffix('').parts
            if parts[1:2] == ('types',):
                continue
            name = '.'.join(parts[:-1] if parts[-1] == '__init__' else parts)
            self.modules[name] = Module(name, path, root)
        # Per instance caches, because the class is rebuilt with other sources in the tests.
        self.pytype = cache(self.pytype)
        self.own_members = cache(self.own_members)

    # -- names -------------------------------------------------------------------------------------

    def lookup(self, dotted: str) -> tuple[str, str] | str | None:
        """Resolve an absolute dotted name to (module, name), or return it unchanged if it is external."""
        parts = dotted.split('.')
        for i in range(len(parts), 0, -1):
            module = '.'.join(parts[:i])
            if module in self.modules:
                return self.resolve(module, '.'.join(parts[i:])) if parts[i:] else None
        return dotted

    def resolve(self, module: str, dotted: str) -> tuple[str, str] | str | None:
        head, _, rest = dotted.partition('.')
        mod = self.modules[module]
        if head in mod.defs:
            value = getattr(mod.defs[head], 'value', None)
            if isinstance(value, (ast.Name, ast.Attribute)) and ast.unparse(value) != head:
                target = self.resolve(module, ast.unparse(value))
                if isinstance(target, tuple):
                    return target
            return None if rest else (module, head)
        if head in mod.imports:
            return self.lookup(mod.imports[head] + (f'.{rest}' if rest else ''))
        for star in mod.stars:
            if star in self.modules and head in self.exports(star):
                return self.resolve(star, dotted)
        return dotted

    def exports(self, module: str) -> list[str]:
        mod = self.modules[module]
        if mod.all is not None:
            return mod.all
        names = [name for star in mod.stars if star in self.modules for name in self.exports(star)]
        names += [name for name in mod.reexports if self.lookup(mod.imports[name]) is not None]
        if mod.is_package:
            names += [name for name in mod.defs if is_public(name) and name not in mod.typing_only]
        return names

    # -- classes -----------------------------------------------------------------------------------

    def bases(self, key: tuple[str, str]) -> list[tuple[str, str] | str]:
        node = self.modules[key[0]].defs[key[1]]
        found = []
        for base in node.bases:
            while isinstance(base, ast.Subscript):
                base = base.value
            target = self.resolve(key[0], ast.unparse(base))
            if isinstance(target, tuple) and not isinstance(self.modules[target[0]].defs[target[1]], ast.ClassDef):
                continue
            if target:
                found.append(target)
        return found

    def pytype(self, key: tuple[str, str] | str) -> type | None:
        """An empty class with the same bases, so that Python computes the MRO."""
        if isinstance(key, str):
            builtin = getattr(builtins, key, None)
            return builtin if isinstance(builtin, type) and issubclass(builtin, BaseException) else None
        bases = tuple(t for t in map(self.pytype, self.bases(key)) if t)
        return type(key[1], bases or (object,), {'key': key})

    def mro(self, key: tuple[str, str]) -> list[tuple[str, str]]:
        return [t.__dict__['key'] for t in self.pytype(key).__mro__ if 'key' in t.__dict__]

    def is_enum(self, key: tuple[str, str]) -> bool:
        return any('enum.Enum' in self.bases(k) or ('discord.enums', 'Enum') in self.bases(k) for k in self.mro(key))

    def own_members(self, key: tuple[str, str]) -> dict[str, tuple[str, str]]:
        """Public members written in the class itself: name -> (kind, source)."""
        mod = self.modules[key[0]]
        node = mod.defs[key[1]]
        members: dict[str, tuple[str, str]] = {}
        decorators = {self._decorator(d) for d in node.decorator_list}
        has_fields = 'dataclass' in decorators or any(
            isinstance(b, str) and b.split('.')[-1] in ('NamedTuple', 'TypedDict') for b in self.bases(key)
        )
        enum = self.is_enum(key)

        def add(name: str, kind: str, line: int) -> None:
            if is_public(name) and (name not in members or members[name][0] == 'method'):
                members[name] = (kind, f'{mod.rel}:{line}')

        def scan(body: list[ast.stmt]) -> None:
            for item in body:
                if isinstance(item, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    names = [self._decorator(d) for d in item.decorator_list]
                    if any(n in ('setter', 'deleter') for n in names):
                        continue
                    add(item.name, 'property' if PROPERTY_DECORATORS & set(names) else 'method', item.lineno)
                elif isinstance(item, ast.Assign):
                    for target in item.targets:
                        if not isinstance(target, ast.Name):
                            continue
                        if isinstance(item.value, ast.Name) and item.value.id in members:
                            add(target.id, members[item.value.id][0], item.lineno)
                        elif enum:
                            add(target.id, 'enum member', item.lineno)
                        elif isinstance(item.value, ast.Call) and ast.unparse(item.value.func) in (
                            'property',
                            '_gen_property',
                        ):
                            add(target.id, 'property', item.lineno)
                elif isinstance(item, ast.AnnAssign) and has_fields and isinstance(item.target, ast.Name):
                    add(item.target.id, 'attribute', item.lineno)
                elif isinstance(item, ast.If):
                    test = ast.unparse(item.test)
                    if test != 'TYPE_CHECKING':
                        scan(item.body)
                    if test != 'not TYPE_CHECKING':
                        scan(item.orelse)

        scan(node.body)
        for name, line in documented_attributes(node):
            if name not in members:
                add(name, 'attribute', line)
        self._add_generated_members(key, node, decorators, members)
        return members

    @staticmethod
    def _decorator(node: ast.expr) -> str:
        return ast.unparse(node.func if isinstance(node, ast.Call) else node).split('.')[-1]

    def _add_generated_members(self, key, node, decorators, members) -> None:
        """Members which discord.py creates with setattr, so that no `def` exists for them."""
        extra: dict[str, tuple[str, str]] = {}
        if 'flatten_user' in decorators:
            for user in self.mro(('discord.user', 'User')):
                if user[0] == 'discord.user':
                    extra = self.own_members(user) | extra
        if '_augment_from_permissions' in decorators:
            flags = self.own_members((key[0], 'Permissions'))
            extra = {name: member for name, member in flags.items() if member[0] == 'property'}
        if key == ('discord.audit_logs', 'AuditLogDiff'):
            mod = self.modules[key[0]]
            for item in mod.defs['AuditLogChanges'].body:
                if isinstance(item, ast.AnnAssign) and ast.unparse(item.target) == 'TRANSFORMERS':
                    for wire, value in zip(item.value.keys, item.value.values):
                        name = value.elts[0].value or wire.value
                        extra.setdefault(name, ('attribute', f'{mod.rel}:{wire.lineno}'))
        for name in DOCS_ONLY_ATTRIBUTES.get(key, '').split():
            extra.setdefault(name, ('attribute', 'docs/api.rst'))
        for name, member in extra.items():
            members.setdefault(name, member)

    # -- output ------------------------------------------------------------------------------------

    def public_names(self) -> tuple[dict[tuple[str, str], str], dict[str, tuple[str, str]]]:
        """Return ({object: canonical id}, {alias id: object})."""
        candidates = defaultdict(list)
        for ns in NAMESPACES:
            if ns not in self.modules:
                continue
            mod = self.modules[ns]
            explicit = {n for n in self.exports(ns) if is_public(n)}
            reachable = set()
            if not mod.is_package or ns == 'discord.ext.tasks':
                reachable = {
                    name
                    for name, node in mod.defs.items()
                    if is_public(name)
                    and name not in mod.typing_only
                    and isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef))
                }
            for name in explicit | reachable:
                target = self.resolve(ns, name)
                if not isinstance(target, tuple):
                    raise ParityError(f'{ns}.{name} is exported but could not be resolved')
                owned = f'{target[0]}.'.startswith(f'{ns}.')
                candidates[target].append(((name not in explicit, name != target[1], not owned, -len(ns)), ns, name))
        for id, target in UNEXPORTED.items():
            if target[1] in getattr(self.modules.get(target[0]), 'defs', ()):
                candidates[target].append(((False,), *id.split('.')))
        canonical, aliases = {}, {}
        for target, found in candidates.items():
            found.sort()
            canonical[target] = f'{found[0][1]}.{found[0][2]}'
            for rank, ns, name in found[1:]:
                if not rank[0]:
                    aliases[f'{ns}.{name}'] = target
        return canonical, aliases

    def public_bases(self, key, canonical) -> list[str]:
        found = []
        for base in self.bases(key):
            if isinstance(base, tuple):
                found += [canonical[base]] if base in canonical else self.public_bases(base, canonical)
        return list(dict.fromkeys(found))

    def public_members(self, key, canonical) -> dict[str, tuple[str, str]]:
        """Own members, plus those of private bases which no public ancestor already provides."""
        mro = self.mro(key)
        inherited = {k for base in mro[1:] if base in canonical for k in self.mro(base)}
        members, seen = {}, set()
        for cls in mro:
            own = self.own_members(cls)
            if cls == key or (cls not in canonical and cls not in inherited):
                members.update({name: member for name, member in own.items() if name not in seen})
            seen |= own.keys()
        return members

    def entries(self) -> list[dict]:
        canonical, aliases = self.public_names()
        found: dict[str, dict] = {}

        def top_level(target: tuple[str, str]) -> tuple[str, str]:
            mod = self.modules[target[0]]
            node = mod.defs[target[1]]
            if isinstance(node, ast.ClassDef):
                kind = 'error' if issubclass(self.pytype(target), BaseException) else 'class'
            elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                kind = 'function'
            else:
                kind = 'constant'
            return kind, f'{mod.rel}:{node.lineno}'

        for target, id in canonical.items():
            kind, source = top_level(target)
            found[id] = {'id': id, 'kind': kind, 'source': source}
            if kind in ('class', 'error'):
                if bases := self.public_bases(target, canonical):
                    found[id]['bases'] = bases
                for name, (member_kind, member_source) in self.public_members(target, canonical).items():
                    found[f'{id}.{name}'] = {'id': f'{id}.{name}', 'kind': member_kind, 'source': member_source}
        for id, target in aliases.items():
            kind, source = top_level(target)
            found[id] = {'id': id, 'kind': kind, 'source': source, 'alias_of': canonical[target]}
        for mod in self.modules.values():
            ns = 'discord.ext.commands' if mod.name.startswith('discord.ext.commands') else 'discord'
            for node in ast.walk(mod.tree):
                if isinstance(node, ast.Call) and node.args and isinstance(node.args[0], ast.Constant):
                    if self._decorator(node) in ('dispatch', '_dispatch') and isinstance(node.args[0].value, str):
                        id = f'{ns}.on_{node.args[0].value}'
                        found.setdefault(id, {'id': id, 'kind': 'event', 'source': f'{mod.rel}:{node.lineno}'})
        return sorted(found.values(), key=lambda e: e['id'])


# --------------------------------------------------------------------------------------------------
# Rust side: read the HTML that `cargo doc` writes. Checked against rustdoc 1.100.
# --------------------------------------------------------------------------------------------------

ITEM_ROW = re.compile(r'<dt(?: id="reexport\.(?P<alias>[^"]+)")?>(?P<body>.*?)</dt>', re.S)
LINK = re.compile(r'<a class="(\w+)" href="([^"#]+)')
MEMBER_ID = re.compile(r' id="(method|tymethod|structfield|variant|associatedconstant)\.([^"]+)"')
TRAIT_IMPL_METHOD = re.compile(r'<section id="method\.[^"]+" class="method trait-impl">.*?</h4>', re.S)
STD_FN_LINK = re.compile(r'<a href="https?://[^"]+" class="fn">(\w+)</a>')
DEREF_TARGET = re.compile(r'trait\.Deref\.html#associatedtype\.Target" class="associatedtype">Target</a> = (.*?)</h4>', re.S)
TYPE_ALIAS = re.compile(r'<pre class="rust item-decl"><code>[^=]*? = (.*?)</code></pre>', re.S)
VARIANT = re.compile(r'<section id="variant\.(\w+)" class="variant">.*?</section>', re.S)
TYPE_KINDS = {'struct', 'enum', 'union', 'trait', 'type'}
FUNCTION_KINDS = {'fn', 'macro', 'attr', 'derive'}
MEMBER_ANCHORS = {'method', 'tymethod', 'structfield', 'associatedconstant'}


class Page:
    def __init__(self, file: str):
        html = Path(file).read_text(encoding='utf-8')
        self.anchors: dict[str, set[str]] = defaultdict(set)
        self.variant_fields: dict[str, set[str]] = defaultdict(set)
        self.payloads: dict[str, list[str]] = {}

        # Methods of std traits (Clone::clone on a channel handle, for example) are not the port of a
        # Python method with the same name. Default::default is, because it is called the same way.
        def drop_std(match: re.Match) -> str:
            fn = STD_FN_LINK.search(match[0])
            return '' if fn and fn[1] != 'default' else match[0]

        for kind, name in MEMBER_ID.findall(TRAIT_IMPL_METHOD.sub(drop_std, html)):
            name = re.sub(r'-\d+$', '', name)
            if kind == 'variant' and '.' in name:
                variant, _, field = name.partition('.')
                if field.startswith('field.'):
                    self.variant_fields[variant].add(field.removeprefix('field.'))
            else:
                self.anchors[name].add(kind)
        # Fields of the target are usable through the outer type but rustdoc lists only its methods.
        targets = DEREF_TARGET.findall(html)
        if Path(file).name.startswith('type.'):
            targets += TYPE_ALIAS.findall(html)
        self.derefs = [link for target in targets for link in local_links(file, target)]
        for match in VARIANT.finditer(html):
            self.payloads[match[1]] = local_links(file, match[0])


def local_links(file: str, html: str) -> list[str]:
    """Documented types of this crate which are linked from a piece of a page."""
    found = []
    for kind, href in LINK.findall(html):
        if kind in TYPE_KINDS and not href.startswith('http'):
            path = os.path.normpath(os.path.join(os.path.dirname(file), href))
            if os.path.exists(path):
                found.append(path)
    return found


class RustDocs:
    """Which paths exist in the documented public API of the crate."""

    def __init__(self, root: Path, error_names: set[str] = frozenset()):
        self.page = cache(Page)
        self._index = cache(self._index)
        # module path -> name -> [(kind, page or None when it belongs to another crate)]
        self.modules: dict[str, dict[str, list[tuple[str, str | None]]]] = {}
        # Follow the links from the root index, so that redirect pages of private modules do not count.
        queue = [(root.name, str(root / 'index.html'), ())] if (root / 'index.html').exists() else []
        while queue:
            path, index, parents = queue.pop()
            names, children = self._names(index, set())
            self.modules[path] = names
            for name, child in sorted(children.items()):
                if child != index and child not in parents:
                    queue.append((f'{path}::{name}', child, (*parents, index)))

        self.paths: dict[str, str] = {}
        self.variants: dict[str, list[str]] = defaultdict(list)
        located = sorted(
            (f'{module}::{name}'.count('::'), f'{module}::{name}', kind, file)
            for module, names in self.modules.items()
            for name, items in names.items()
            for kind, file in items
            if file
        )
        for _, path, kind, file in located:
            if self.paths.setdefault(file, path) != path or kind != 'enum':
                continue
            enum = path.rpartition('::')[2]
            if enum.endswith('Error') or enum in error_names:
                for variant in self.page(file).payloads:
                    self.variants[variant].append(f'{path}::{variant}')

    def _index(self, index: str):
        html = Path(index).read_text(encoding='utf-8')
        names, children, globs = defaultdict(list), {}, []
        for row in ITEM_ROW.finditer(html):
            alias, body = row['alias'], row['body']
            if 'Restricted Visibility' in body:
                continue
            links = LINK.findall(body)
            if not links:
                if alias:
                    names[alias].append(('reexport', None))
                continue
            kind, href = links[-1]
            file = None if href.startswith('http') else os.path.normpath(os.path.join(os.path.dirname(index), href))
            if '::*;' in body:
                if file and kind == 'mod':
                    globs.append(file)
                continue
            if file and not os.path.exists(file):
                continue
            if kind == 'mod':
                name = alias or os.path.basename(os.path.dirname(href))
                if file:
                    children[name] = file
                names[name].append((kind, file))
            else:
                name = alias or os.path.basename(href).split('.')[1]
                names[name].append((kind, file))
        return names, children, globs

    def _names(self, index: str, seen: set[str]):
        """Names of a module, including those that arrive through `pub use module::*`."""
        seen.add(index)
        names, children, globs = self._index(index)
        names, children = {k: list(v) for k, v in names.items()}, dict(children)
        for target in globs:
            if target not in seen and os.path.exists(target):
                more, more_children = self._names(target, seen)
                for name, items in more.items():
                    names.setdefault(name, items)
                children = more_children | children
        return names, children

    def items(self, path: str) -> list[tuple[str, str | None]]:
        module, _, name = path.rpartition('::')
        return self.modules.get(module, {}).get(name, [])

    def has_item(self, path: str, kinds: set[str]) -> bool:
        return any(kind in kinds or kind == 'reexport' for kind, _ in self.items(path))

    def member(self, owner: str, name: str, kinds: set[str]) -> str | None:
        """The path of a member, looking through Deref targets and enum variant payloads."""
        for kind, file in self.items(owner):
            if file and kind in TYPE_KINDS and self._page_has(file, name, kinds):
                return f'{owner}::{name}'
        enum, _, variant = owner.rpartition('::')
        for kind, file in self.items(enum):
            if file and kind == 'enum' and variant in self.page(file).payloads:
                page = self.page(file)
                if name in page.variant_fields[variant]:
                    return f'{owner}::{name}'
                for payload in page.payloads[variant]:
                    if payload in self.paths and self._page_has(payload, name, kinds):
                        return f'{self.paths[payload]}::{name}'
        return None

    def _page_has(self, file: str, name: str, kinds: set[str]) -> bool:
        queue, seen = [file], set()
        while queue:
            file = queue.pop()
            if file in seen:
                continue
            seen.add(file)
            page = self.page(file)
            if page.anchors.get(name, set()) & kinds:
                return True
            queue += page.derefs
        return False

    def exists(self, path: str) -> bool:
        owner, _, name = path.rpartition('::')
        return bool(self.items(path)) or self.member(owner, name, MEMBER_ANCHORS | {'variant'}) == path


# --------------------------------------------------------------------------------------------------
# Tests
# --------------------------------------------------------------------------------------------------

BLANK = re.compile(
    r'''//[^\n]*|/\*.*?\*/|\b(?:b|c)?r(?P<h>\#*)".*?"(?P=h)|"(?:\\.|[^"\\])*"'''
    r"""|'(?:\\(?:x[0-9a-fA-F]{2}|u\{[^}]*\}|.)|[^\\'\n])'""",
    re.S,
)
TEST_FN = re.compile(
    r'#\[\s*(?:\w+::)*test\b[^\]]*\]((?:\s*#\[[^\]]*\])*)\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)'
)
BRACE = re.compile(r'[{}]')
WORD = re.compile(r'\b(?:r#)?[A-Za-z_]\w*')
PAIR = re.compile(r'\b([A-Za-z_]\w*)::(?=((?:r#)?[A-Za-z_]\w*))')


class Test:
    def __init__(self, file: str, name: str, body: str, ignored: bool):
        self.id, self.file, self.name = f'{file}::{name}', file, name
        self.words = set(WORD.findall(body))
        self.pairs = set(PAIR.findall(body))
        self.size, self.ignored = len(body), ignored


class Tests:
    def __init__(self, root: Path):
        self.by_word: dict[str, list[Test]] = defaultdict(list)
        self.file_words: dict[str, set[str]] = {}
        self.ids: set[str] = set()
        for folder in ('src', 'tests', 'macros'):
            for path in sorted((root / folder).rglob('*.rs')):
                file = path.relative_to(root)
                if 'target' not in file.parts:
                    self._read(file, path.read_text(encoding='utf-8'))

    def _read(self, file: Path, text: str) -> None:
        # Comments and literals are blanked: a JSON fixture with "mention" in it does not test `mention`.
        text = BLANK.sub(lambda m: re.sub(r'[^\n]', ' ', m[0]), text)
        rel = file.as_posix()
        found = []
        for match in TEST_FN.finditer(text):
            start = text.find('{', match.end())
            depth, end = 0, len(text)
            for brace in BRACE.finditer(text, start):
                depth += 1 if brace[0] == '{' else -1
                if not depth:
                    end = brace.end()
                    break
            before = text[max(text.rfind(c, 0, match.start()) for c in ';{}') + 1 : match.start()]
            found.append(Test(rel, match[2], text[start:end], 'ignore' in before + match[1]))
        if found:
            # src/utils.rs is about `utils` even if it never says so.
            self.file_words[rel] = set(WORD.findall(text)) | set(file.with_suffix('').parts)
        for test in found:
            self.ids.add(test.id)
            for word in test.words:
                self.by_word[word].append(test)

    def find(self, names: list[str], owners: list[str] | None) -> str | None:
        """The strongest test which uses one of `names`, and one of `owners` in its body or file."""
        best = None
        for name in names:
            for test in self.by_word.get(name, ()):
                in_body = owners is None or any(o in test.words for o in owners)
                if not in_body and not any(o in self.file_words[test.file] for o in owners):
                    continue
                paired = any((o, name) in test.pairs for o in owners or ())
                own = not owners or owners[0] in test.words
                key = (test.ignored, not paired, not in_body, not own, name not in test.name, test.size, test.id)
                if best is None or key < best:
                    best = key
        return best and best[-1]


# --------------------------------------------------------------------------------------------------
# Overrides and linking
# --------------------------------------------------------------------------------------------------

BAD_REASON = re.compile(
    r'too (hard|difficult|complex|much)|rarely used|(not|n.t) (needed|necessary|implemented|important|worth)|unnecessary'
    r'|nobody|no one uses|unused|low priority|\b(todo|tbd|fixme|later|wip)\b|not yet|out of time|no time|skip',
    re.I,
)


def load_overrides(path: Path, ids: set[str]) -> dict:
    """Read overrides.toml. Every mistake in it is reported at once."""
    data, duplicates = {}, []
    # overrides.d lets people working in parallel keep their entries in files of their own.
    for file in [path, *sorted(path.with_suffix('.d').glob('*.toml'))]:
        if file.exists():
            for table, entries in tomllib.loads(file.read_text(encoding='utf-8')).items():
                merged = data.setdefault(table, {})
                duplicates += [f'{id}: listed twice in [{table}]' for id in merged.keys() & entries.keys()]
                merged.update(entries)
    errors = duplicates + [f'unknown table [{name}]' for name in data.keys() - {'renamed', 'not_applicable', 'tests'}]
    renamed, tests = data.get('renamed', {}), dict(data.get('tests', {}))
    not_applicable: dict[str, str] = {}

    def check_reason(id: str, reason) -> None:
        if not isinstance(reason, str) or len(reason.split()) < 4:
            errors.append(f'{id}: the reason is empty or too short to be specific')
        elif bad := BAD_REASON.search(reason):
            errors.append(f'{id}: "{bad[0]}" is not a reason; say what makes it impossible or meaningless in Rust')

    for id, reason in data.get('not_applicable', {}).items():
        check_reason(id, reason)
        matched = [i for i in ids if i.startswith(id[:-1])] if id.endswith('.*') else [id] if id in ids else []
        if not matched:
            errors.append(f'{id}: unknown id in [not_applicable]')
        for i in matched:
            if i in renamed:
                errors.append(f'{i}: both renamed and not_applicable')
            if id == i or i not in not_applicable:
                not_applicable[i] = reason
    for id, value in renamed.items():
        if id not in ids:
            errors.append(f'{id}: unknown id in [renamed]')
        if not isinstance(value, dict) or not value.get('rust') or value.keys() - {'rust', 'reason', 'test'}:
            errors.append(f'{id}: [renamed] needs `rust` and `reason`, and optionally `test`')
            continue
        check_reason(id, value.get('reason'))
        if 'test' in value:
            tests.setdefault(id, value['test'])
    for id in tests:
        if id not in ids:
            errors.append(f'{id}: unknown id in [tests]')
        elif id in not_applicable:
            errors.append(f'{id}: has a test but is not_applicable')
    if errors:
        raise ParityError(f'{path.name} has errors:\n  ' + '\n  '.join(sorted(errors)))
    return {'renamed': renamed, 'not_applicable': not_applicable, 'tests': tests}


def camel(name: str) -> str:
    return ''.join(part[:1].upper() + part[1:] for part in name.split('_'))


def rust_names(entry: dict) -> list[str]:
    name = entry['id'].rpartition('.')[2]
    if entry['kind'] == 'event':
        return [camel(name.removeprefix('on_'))]
    if entry['kind'] == 'enum member':
        return [camel(name)]
    if name in KEYWORDS:
        return [f'{name}_', name]
    return [name]


class Linker:
    def __init__(self, entries: list[dict], overrides: dict, docs: RustDocs, tests: Tests):
        self.entries = {e['id']: e for e in entries}
        self.overrides, self.docs, self.tests = overrides, docs, tests
        self.owners = cache(self.owners)
        children = defaultdict(list)
        for entry in entries:
            for base in entry.get('bases', ()):
                children[base].append(entry['id'])
        self.children = children

    def owners(self, id: str) -> list[str]:
        """Every Rust path which stands for a Python class or exception."""
        name = id.rpartition('.')[2]
        if id in self.overrides['renamed']:
            path = self.overrides['renamed'][id]['rust']
            return [path] if self.docs.exists(path) else []
        default = id.replace('.', '::')
        found = [default] if self.docs.has_item(default, TYPE_KINDS) else []
        if self.entries[id]['kind'] == 'error':
            namespace = default.rpartition('::')[0]
            found += sorted(self.docs.variants[name], key=lambda p: (not p.startswith(namespace), p.count('::'), p))
        return found

    def locate(self, entry: dict) -> str | None:
        id, kind = entry['id'], entry['kind']
        if id in self.overrides['renamed']:
            path = self.overrides['renamed'][id]['rust']
            return path if self.docs.exists(path) else None
        if kind in ('class', 'error'):
            return next(iter(self.owners(id)), None)
        owner = id.rpartition('.')[0]
        if kind in MEMBER_KINDS:
            anchors = {'variant', 'associatedconstant'} if kind == 'enum member' else MEMBER_ANCHORS
            for path in self.owners(owner):
                for name in rust_names(entry):
                    if found := self.docs.member(path, name, anchors):
                        return found
            return None
        modules = [owner.replace('.', '::')]
        if kind == 'event':
            modules = [f'{modules[0]}::events', 'discord::events']
        allowed = {'event': TYPE_KINDS, 'function': FUNCTION_KINDS}.get(kind, FUNCTION_KINDS | {'constant', 'static', 'struct'})
        for module in modules:
            for name in rust_names(entry):
                if self.docs.has_item(f'{module}::{name}', allowed):
                    return f'{module}::{name}'
        return None

    def find_test(self, entry: dict, rust: str) -> str | None:
        kind = entry['kind']
        owner, _, name = rust.rpartition('::')
        owner = owner.rpartition('::')[2]
        if name in KEYWORDS:  # rustdoc shows `r#type` as `type`
            name = f'r#{name}'
        if kind in ('class', 'error'):
            return self.tests.find([name], None)
        if kind == 'event':
            return self.tests.find([entry['id'].rpartition('.')[2]], None) or self.tests.find([name], ['events'])
        if kind in MEMBER_KINDS:
            python_owner = entry['id'].rpartition('.')[0]
            # A member of a base class may be tested through any class that inherits it.
            family = [owner, python_owner.rpartition('.')[2]]
            queue = [python_owner]
            for id in queue:
                new = [child for child in self.children[id] if child not in queue]
                queue += new
                family += [child.rpartition('.')[2] for child in new]
            return self.tests.find([name], list(dict.fromkeys(family)))
        return self.tests.find([name], [owner])

    def link(self, entry: dict) -> dict:
        id = entry['id']
        base = {k: entry[k] for k in ('id', 'kind')}
        tail = {k: entry[k] for k in ('source', 'bases', 'alias_of') if k in entry}
        if id in self.overrides['not_applicable']:
            return base | {'status': 'not_applicable', 'reason': self.overrides['not_applicable'][id]} | tail
        rust = self.locate(entry)
        renamed = self.overrides['renamed'].get(id)
        if rust is None:
            note = f'no rust item (override path {renamed["rust"]} not found)' if renamed else 'no rust item'
            return base | {'status': 'missing', 'note': note} | tail
        test = self.overrides['tests'].get(id)
        if test and test not in self.tests.ids:
            return base | {'status': 'missing', 'rust': rust, 'note': f'untested (override test {test} not found)'} | tail
        test = test or self.find_test(entry, rust)
        if test is None:
            return base | {'status': 'missing', 'rust': rust, 'note': 'untested'} | tail
        if renamed:
            return base | {'status': 'renamed', 'rust': rust, 'test': test, 'reason': renamed['reason']} | tail
        return base | {'status': 'done', 'rust': rust, 'test': test} | tail

    def run(self) -> list[dict]:
        return [self.link(entry) for entry in self.entries.values()]


# --------------------------------------------------------------------------------------------------
# Commands
# --------------------------------------------------------------------------------------------------


class Project:
    def __init__(self, root: Path):
        self.root = root
        self.api = root / 'parity' / 'api.json'
        self.overrides = root / 'parity' / 'overrides.toml'
        self.docs_root = root / 'target' / 'doc' / 'discord'
        sources = sorted(root.glob('reference/discord_py-*/discord'))
        self.reference = sources[-1] if sources else None

    def read(self) -> dict:
        if not self.api.exists():
            raise ParityError(f'{self.api} does not exist and there is no reference source to create it from')
        return json.loads(self.api.read_text(encoding='utf-8'))

    def source_entries(self) -> tuple[str, list[dict]]:
        """The extracted list, from the source if it is here and from api.json if not (as in CI)."""
        if self.reference:
            return self.reference.parent.name.removeprefix('discord_py-'), Source(self.reference).entries()
        data = self.read()
        return data['version'], data['entries']

    def compute(self) -> tuple[dict, Linker]:
        version, entries = self.source_entries()
        overrides = load_overrides(self.overrides, {e['id'] for e in entries})
        errors = {e['id'].rpartition('.')[2] for e in entries if e['kind'] == 'error'}
        linker = Linker(entries, overrides, RustDocs(self.docs_root, errors), Tests(self.root))
        return {'version': version, 'entries': linker.run()}, linker

    def write(self, data: dict) -> None:
        lines = ',\n'.join(json.dumps(entry, ensure_ascii=False) for entry in data['entries'])
        text = f'{{\n"version": {json.dumps(data["version"])},\n"entries": [\n{lines}\n]\n}}\n'
        self.api.write_text(text, encoding='utf-8', newline='\n')


def cmd_extract(project: Project, args) -> int:
    if not project.reference:
        raise ParityError('reference/discord_py-*/discord is not here; download the source from PyPI first')
    version, entries = project.source_entries()
    known = {e['id']: e for e in project.read()['entries']} if project.api.exists() else {}
    merged = []
    for entry in entries:
        old = known.get(entry['id'], {'status': 'missing', 'note': 'not linked'})
        status = {k: old[k] for k in ('status', 'rust', 'test', 'reason', 'note') if k in old}
        merged.append({'id': entry['id'], 'kind': entry['kind']} | status | entry)
    project.write({'version': version, 'entries': merged})
    print(f'{len(merged)} entries: ' + ', '.join(f'{n} {k}' for k, n in Counter(e['kind'] for e in merged).most_common()))
    return 0


def differences(data: dict) -> str:
    """DIFFERENCES.md: every name that is spelled differently here or left out."""
    lines = [
        '# Names that differ from discord.py', '',
        f'Generated by `parity/parity.py link` for discord.py {data["version"]}. Every name that is not listed is the same',
        'here, apart from CamelCase events and enum members.',
    ]
    groups = defaultdict(list)
    for e in data['entries']:
        if e['status'] in ('renamed', 'not_applicable'):
            owner = e['id'].rpartition('.')[0] if e['kind'] in MEMBER_KINDS else 'Types and functions'
            here = f'`{e["rust"].removeprefix("discord::")}`' if 'rust' in e else 'none'
            groups[owner].append(f'| `{e["id"].removeprefix("discord.")}` | {here} | {e["reason"]} |'.replace('\n', ' '))
    for owner in sorted(groups):
        lines += ['', f'## {owner.removeprefix("discord.")}', '', '| discord.py | Here | Why |', '|---|---|---|', *groups[owner]]
    return '\n'.join(lines) + '\n'


def cmd_link(project: Project, args) -> int:
    data, _ = project.compute()
    project.write(data)
    (project.root / 'DIFFERENCES.md').write_text(differences(data), encoding='utf-8', newline='\n')
    if not project.docs_root.exists():
        print(f'note: {project.docs_root} does not exist, so nothing can be found. Run `cargo doc --no-deps` first.')
    count = Counter(e['status'] for e in data['entries'])
    print(', '.join(f'{count[s]} {s}' for s in STATUSES))
    return 0


def cmd_check(project: Project, args) -> int:
    recorded = project.read()
    if not project.docs_root.exists() and any('rust' in e for e in recorded['entries']):
        raise ParityError(f'{project.docs_root} does not exist. Run `cargo doc --no-deps` first.')
    computed, linker = project.compute()
    problems = []
    for e in recorded['entries']:
        if 'rust' in e and not linker.docs.exists(e['rust']):
            problems.append(f'{e["id"]}: {e["rust"]} is not in the rustdoc output')
        if 'test' in e and e['test'] not in linker.tests.ids:
            problems.append(f'{e["id"]}: test {e["test"]} does not exist')
        if e['status'] in ('not_applicable', 'renamed') and not e.get('reason'):
            problems.append(f'{e["id"]}: {e["status"]} without a reason')
        if e['status'] in ('done', 'renamed') and not ('rust' in e and 'test' in e):
            problems.append(f'{e["id"]}: {e["status"]} without a rust path and a test')
        if args.strict and e['status'] == 'missing':
            problems.append(f'{e["id"]}: missing ({e.get("note", "no note")})')
    old, new = ({e['id']: e for e in d['entries']} for d in (recorded, computed))
    stale = [id for id in sorted(old.keys() | new.keys()) if old.get(id) != new.get(id)]
    for id in stale[:20]:
        problems.append(f'{id}: stale, link gives {json.dumps(new.get(id))}')
    if stale or recorded['version'] != computed['version']:
        problems.append(f'api.json is stale ({len(stale)} entries differ). Run `python -I parity/parity.py link`.')
    if problems:
        print('\n'.join(problems))
        print(f'parity check failed: {len(problems)} problems')
        return 1
    print('parity check passed')
    return 0


def cmd_report(project: Project, args) -> int:
    entries = project.read()['entries']

    def namespace(id: str) -> str:
        return max((ns for ns in NAMESPACES if id.startswith(f'{ns}.')), key=len)

    if args.missing is not None:
        prefix = args.missing.rstrip('.')
        groups = defaultdict(list)
        for e in entries:
            if e['status'] == 'missing' and (not prefix or e['id'] == prefix or e['id'].startswith(f'{prefix}.')):
                owner, _, name = e['id'].rpartition('.')
                if e['kind'] not in MEMBER_KINDS:
                    owner = f'{owner} ({e["kind"]})'
                groups[owner, e['note']].append(name)
        for (owner, note), names in groups.items():
            print(f'{owner} [{note}]: {" ".join(names)}')
        print(f'{sum(map(len, groups.values()))} missing')
        return 0

    def table(title: str, key) -> None:
        counts = defaultdict(Counter)
        for e in entries:
            counts[key(e)][e['status']] += 1
        print(f'{title:<28}' + ''.join(f'{s:>15}' for s in (*STATUSES, 'total')))
        for name, count in sorted(counts.items()):
            print(f'{name:<28}' + ''.join(f'{n:>15}' for n in (*(count[s] for s in STATUSES), count.total())))
        print()

    table('module', lambda e: namespace(e['id']))
    table('kind', lambda e: e['kind'])
    table('all', lambda e: '')
    notes = Counter(e['note'].partition(' (')[0] for e in entries if e['status'] == 'missing')
    print('missing: ' + ', '.join(f'{n} {note}' for note, n in notes.most_common()))
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parent.parent, help='repository root')
    commands = parser.add_subparsers(required=True)
    extract = commands.add_parser('extract', help='write the list of public names in discord.py to api.json')
    extract.set_defaults(run=cmd_extract)
    link = commands.add_parser('link', help='compute the status of every entry in api.json')
    link.set_defaults(run=cmd_link)
    check = commands.add_parser('check', help='fail if api.json is wrong or stale')
    check.set_defaults(run=cmd_check)
    check.add_argument('--strict', action='store_true', help='also fail if anything is missing')
    report = commands.add_parser('report', help='print counts, or the missing ids under a prefix')
    report.set_defaults(run=cmd_report)
    report.add_argument('--missing', metavar='PREFIX', help='for example discord.Member; "" means everything')
    args = parser.parse_args(argv)
    try:
        return args.run(Project(args.root), args)
    except ParityError as error:
        print(f'error: {error}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main())
