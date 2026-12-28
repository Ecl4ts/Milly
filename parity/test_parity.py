"""Tests of parity.py. Run with `python -I parity/test_parity.py`.

The HTML below was copied from the output of rustdoc 1.100 and shortened to the parts that parity.py reads.
"""

import contextlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

# `python -I` leaves this folder out of sys.path.
spec = importlib.util.spec_from_file_location('parity', Path(__file__).with_name('parity.py'))
parity = importlib.util.module_from_spec(spec)
sys.modules['parity'] = parity
spec.loader.exec_module(parity)

PYTHON = {
    '__init__.py': '''
from typing import NamedTuple
from .user import *
from .enums import *
from .flags import *
from .errors import *
from . import abc as abc, utils as utils, app_commands as app_commands
class VersionInfo(NamedTuple):
    major: int
version_info: VersionInfo = VersionInfo(2)
del VersionInfo
''',
    'abc.py': '''
__all__ = ('Messageable',)
class Messageable:
    async def send(self): ...
    def _private(self): ...
''',
    'utils.py': '''
from typing import TYPE_CHECKING, overload
__all__ = ('find', 'MISSING')
if TYPE_CHECKING:
    class OnlyTyping: ...
class _Sentinel: ...
MISSING = _Sentinel()
@overload
def find(a: int): ...
def find(a): ...
def copy_doc(a): ...
def _hidden(): ...
''',
    'user.py': '''
import discord.abc
from .utils import cached_slot_property
__all__ = ('User', 'Message', 'Colour', 'Color')
class NotExported: ...
class BaseUser:
    """Base.

    Attributes
    -----------
    id: :class:`int`
        The id.
    """
    @property
    def mention(self): ...
    def overridden(self): ...
class User(BaseUser, discord.abc.Messageable):
    """A user.

    Attributes
    -----------
    name, nick: :class:`str`
        The names.

        note: not an attribute
    type: Optional[:class:`int`]
        A keyword in Rust.

    Methods
    --------
    nothing: here
    """
    def overridden(self): ...
    def __eq__(self, other): ...
class Message(User):
    @cached_slot_property('_x')
    def jump_url(self): ...
    @jump_url.setter
    def jump_url(self, value): ...
    def clone(self): ...
class Colour:
    @classmethod
    def default(cls): ...
    @property
    def colour(self): ...
    color = colour
Color = Colour
''',
    'enums.py': '''
from enum import Enum
__all__ = ('ChannelType',)
class ChannelType(Enum):
    text = 0
    news_thread = 10
    news = 10
    _secret = 3
    def __str__(self): ...
    @property
    def pretty(self): ...
''',
    'flags.py': '''
__all__ = ('Intents',)
class flag_value: ...
class BaseFlags:
    value: int
class Intents(BaseFlags):
    @flag_value
    def guilds(self): return 1
    @alias_flag_value
    def members(self): return 2
''',
    'errors.py': '''
__all__ = ('DiscordException', 'HTTPException', 'Forbidden', 'MissingPermissions')
class DiscordException(Exception): ...
class HTTPException(DiscordException):
    """Attributes

    Attributes
    ----------
    status: :class:`int`
    """
class Forbidden(HTTPException): ...
class MissingPermissions(DiscordException):
    """Raised.

    Attributes
    ----------
    missing_permissions: List[:class:`str`]
    """
''',
    'state.py': '''
class State:
    def parse(self):
        self.dispatch('message', 1)
        self.dispatch(
            'raw_reaction_add', 1)
        self.dispatch(variable)
''',
    'app_commands/__init__.py': 'from .checks import Cooldown as Cooldown\n',
    'app_commands/checks.py': '__all__ = ()\nclass Cooldown:\n    def reset(self): ...\n',
    'ext/commands/__init__.py': 'from .core import *\n',
    'ext/commands/core.py': '''
from discord.app_commands import Cooldown
import discord
__all__ = ('command', 'Cooldown', 'Bot')
def command(): ...
class BotBase:
    def add_cog(self):
        self.dispatch('command_error', 1)
class Bot(BotBase, discord.User): ...
''',
    'types/user.py': 'class User: ...\n',
}

STD = 'https://doc.rust-lang.org/1.100.1/core'


def row(kind, name, href=None):
    href = href or f'{kind}.{name}.html'
    return f'<dt><a class="{kind}" href="{href}" title="{kind} discord::{name}">{name}</a></dt><dd>Docs</dd>'


def module(*rows):
    return f'<h2 id="structs" class="section-header">Structs</h2><dl class="item-table">{"".join(rows)}</dl>'


def anchor(kind, name):
    return f'<section id="{kind}.{name}" class="{kind}"><h4 class="code-header">pub fn <a href="#{kind}.{name}" class="fn">{name}</a>(&amp;self)</h4></section>'


def trait_method(name, href):
    return (
        f'<section id="method.{name}" class="method trait-impl"><a class="src rightside" href="../src/discord/lib.rs.html#1">Source</a>'
        f'<a href="#method.{name}" class="anchor">§</a><h4 class="code-header">fn <a href="{href}#method.{name}" class="fn">{name}</a>(&amp;self) -&gt; Self</h4></section>'
    )


def deref(target):
    return (
        '<section id="associatedtype.Target" class="associatedtype trait-impl"><a href="#associatedtype.Target" class="anchor">§</a>'
        f'<h4 class="code-header">type <a href="{STD}/ops/deref/trait.Deref.html#associatedtype.Target" class="associatedtype">Target</a> = {target}</h4></section>'
        '<section id="associatedtype.Target-1" class="associatedtype trait-impl"><h4 class="code-header">type '
        f'<a href="{STD}/ops/deref/trait.Receiver.html#associatedtype.Target" class="associatedtype">Target</a> = T</h4></section>'
    )


def field(name):
    return f'<span id="structfield.{name}" class="structfield section-header"><a href="#structfield.{name}" class="anchor field">§</a><code>{name}: u64</code></span>'


def variant(name, payload=''):
    return f'<section id="variant.{name}" class="variant"><a href="#variant.{name}" class="anchor">§</a><h3 class="code-header">{name}{payload}</h3></section>'


ARC = f'<a class="struct" href="{STD}/sync/struct.Arc.html" title="struct alloc::sync::Arc">Arc</a>'
RUSTDOC = {
    'index.html': '<h2 id="reexports" class="section-header">Re-exports</h2><dl class="item-table reexports">'
    '<dt id="reexport.Color"><code>pub use colour::<a class="struct" href="colour/struct.Colour.html" title="struct discord::colour::Colour">Colour</a> as Color;</code></dt>'
    '<dt><code>pub use <a class="mod" href="errors/index.html" title="mod discord::errors">errors</a>::*;</code></dt></dl>'
    + module(
        *(row('mod', m, f'{m}/index.html') for m in ('abc', 'colour', 'errors', 'events', 'ext', 'utils')),
        row('struct', 'User'),
        row('struct', 'Message'),
        row('struct', 'MessageData'),
        row('enum', 'ChannelType'),
        row('struct', 'Intents'),
    ),
    'struct.User.html': deref('<a class="struct" href="struct.UserData.html" title="struct discord::UserData">UserData</a>')
    + trait_method('send', 'abc/trait.Messageable.html'),
    'struct.UserData.html': field('id') + field('name') + field('type') + anchor('method', 'mention'),
    'struct.Message.html': deref(f'{ARC}&lt;<a class="struct" href="struct.MessageData.html" title="struct discord::MessageData">MessageData</a>&gt;')
    + trait_method('clone', f'{STD}/clone/trait.Clone.html'),
    'struct.MessageData.html': field('jump_url'),
    # Left behind by an older build: the index does not link it.
    'struct.Cooldown.html': anchor('method', 'reset'),
    'enum.ChannelType.html': variant('Text') + variant('NewsThread') + anchor('associatedconstant', 'News'),
    'struct.Intents.html': anchor('method', 'guilds') + anchor('method', 'members-1'),
    'abc/index.html': module(row('trait', 'Messageable')),
    'abc/trait.Messageable.html': anchor('method', 'send'),
    'colour/index.html': module(row('struct', 'Colour')),
    'colour/struct.Colour.html': trait_method('default', f'{STD}/default/trait.Default.html') + anchor('method', 'colour'),
    'errors/index.html': module(row('enum', 'Error'), row('struct', 'HTTPException')),
    'errors/enum.Error.html': variant('Forbidden', '(<a class="struct" href="struct.HTTPException.html" title="struct discord::errors::HTTPException">HTTPException</a>)')
    + variant('MissingPermissions')
    + '<div class="sub-variant" id="variant.MissingPermissions.fields"><span id="variant.MissingPermissions.field.missing_permissions" class="section-header"></span></div>',
    'errors/struct.HTTPException.html': field('status'),
    'events/index.html': module(row('struct', 'Message'), row('struct', 'RawReactionAdd')),
    'events/struct.Message.html': '',
    'events/struct.RawReactionAdd.html': '',
    'ext/index.html': module(row('mod', 'commands', 'commands/index.html')),
    'ext/commands/index.html': module(row('attr', 'command')),
    'ext/commands/attr.command.html': '',
    'utils/index.html': module(row('fn', 'find')),
    'utils/fn.find.html': '',
}

RUST = {
    'src/user.rs': '''
struct User;
#[cfg(test)]
mod tests {
    #[test]
    fn names() { let x = "}"; let c = '{'; assert_eq!(user().name, user().id); /* } */ }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn mention_live() { User::mention(&user()); }
    #[test]
    fn json() { let s = r#"{"guilds": "Intents }"}"#; } // Intents::members
}
''',
    'tests/all.rs': '''
use discord::utils;
#[test]
fn types() { let u: User = user(); u.mention(); u.r#type; }
#[test]
fn channel_type() { assert_ne!(ChannelType::Text, ChannelType::NewsThread); }
#[test]
fn errors() { matches!(e, Error::Forbidden(HTTPException { status: 403 })); }
#[test]
fn find_it() { find(|_| true); }
#[test]
fn bot_sends() { Message::send(); on_message(); events::RawReactionAdd; }
''',
}


class ParityTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        for base, files in (('reference/discord_py-9.9/discord', PYTHON), ('target/doc/discord', RUSTDOC), ('.', RUST)):
            for name, text in files.items():
                self.write(f'{base}/{name}', text)
        self.write('parity/overrides.toml', '')

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8')

    def run_tool(self, *args):
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            code = parity.main(['--root', str(self.root), *args])
        return code, out.getvalue()

    def entries(self):
        return {e['id']: e for e in json.loads((self.root / 'parity/api.json').read_text(encoding='utf-8'))['entries']}

    def link(self):
        code, out = self.run_tool('link')
        self.assertEqual(code, 0, out)
        return self.entries()

    def test_extract(self):
        self.assertEqual(self.run_tool('extract')[0], 0)
        kinds = {id: e['kind'] for id, e in self.entries().items()}
        user = {
            'discord.User': 'class',
            'discord.User.id': 'attribute',
            'discord.User.mention': 'property',
            'discord.User.name': 'attribute',
            'discord.User.nick': 'attribute',
            'discord.User.overridden': 'method',
            'discord.User.type': 'attribute',
        }
        self.assertEqual({id: k for id, k in kinds.items() if id.startswith('discord.User')}, user)
        # Nothing that Message inherits is repeated, and neither is what Bot gets from User.
        self.assertEqual(
            {id for id in kinds if id.startswith(('discord.Message', 'discord.ext.commands.Bot'))},
            {'discord.Message', 'discord.Message.jump_url', 'discord.Message.clone', 'discord.ext.commands.Bot', 'discord.ext.commands.Bot.add_cog'},
        )
        for id, kind in {
            'discord.ChannelType.news_thread': 'enum member',
            'discord.ChannelType.pretty': 'property',
            'discord.Intents.guilds': 'property',
            'discord.Intents.members': 'property',
            'discord.Colour.color': 'property',
            'discord.Color': 'class',
            'discord.HTTPException': 'error',
            'discord.HTTPException.status': 'attribute',
            'discord.on_raw_reaction_add': 'event',
            'discord.ext.commands.on_command_error': 'event',
            'discord.ext.commands.command': 'function',
            'discord.ext.commands.Cooldown': 'class',
            'discord.app_commands.Cooldown.reset': 'method',
            'discord.utils.copy_doc': 'function',
            'discord.utils.MISSING': 'constant',
            'discord.version_info': 'constant',
        }.items():
            self.assertEqual(kinds.get(id), kind, id)
        for id in ('discord.NotExported', 'discord.utils.OnlyTyping', 'discord.VersionInfo', 'discord.ChannelType._secret', 'discord.State'):
            self.assertNotIn(id, kinds)
        entries = self.entries()
        self.assertEqual(entries['discord.User']['bases'], ['discord.abc.Messageable'])
        self.assertEqual(entries['discord.ext.commands.Cooldown']['alias_of'], 'discord.app_commands.Cooldown')
        self.assertEqual(entries['discord.User.nick']['source'], 'discord/user.py:22')

    def test_link(self):
        entries = self.link()
        for id, rust, test in (
            ('discord.User.id', 'discord::User::id', 'src/user.rs::names'),  # field behind Deref
            ('discord.User.mention', 'discord::User::mention', 'tests/all.rs::types'),  # not the ignored test
            ('discord.User.type', 'discord::User::type', 'tests/all.rs::types'),
            ('discord.abc.Messageable.send', 'discord::abc::Messageable::send', 'tests/all.rs::bot_sends'),  # subclass
            ('discord.ChannelType.news_thread', 'discord::ChannelType::NewsThread', 'tests/all.rs::channel_type'),
            ('discord.Forbidden', 'discord::Error::Forbidden', 'tests/all.rs::errors'),
            ('discord.HTTPException.status', 'discord::HTTPException::status', 'tests/all.rs::errors'),
            ('discord.on_message', 'discord::events::Message', 'tests/all.rs::bot_sends'),
            ('discord.on_raw_reaction_add', 'discord::events::RawReactionAdd', 'tests/all.rs::bot_sends'),
            ('discord.utils.find', 'discord::utils::find', 'tests/all.rs::find_it'),
        ):
            self.assertEqual(entries[id].get('rust'), rust, id)
            self.assertEqual((entries[id]['status'], entries[id].get('test')), ('done', test), id)
        for id, rust in (
            ('discord.Message.jump_url', 'discord::Message::jump_url'),  # Deref through Arc
            ('discord.MissingPermissions.missing_permissions', 'discord::Error::MissingPermissions::missing_permissions'),
            ('discord.ChannelType.news', 'discord::ChannelType::News'),
            ('discord.Intents.members', 'discord::Intents::members'),  # only in a comment
            ('discord.Intents.guilds', 'discord::Intents::guilds'),  # only in a string
            ('discord.Color', 'discord::Color'),
            ('discord.ext.commands.command', 'discord::ext::commands::command'),
        ):
            self.assertEqual((entries[id].get('rust'), entries[id]['note']), (rust, 'untested'), id)
        for id in ('discord.Message.clone', 'discord.app_commands.Cooldown', 'discord.Colour', 'discord.User.nick'):
            self.assertEqual(entries[id]['note'], 'no rust item', id)

    def test_std_default_and_payload_members(self):
        docs = parity.RustDocs(self.root / 'target/doc/discord')
        self.assertTrue(docs.exists('discord::colour::Colour::default'))
        self.assertFalse(docs.exists('discord::Message::clone'))
        self.assertFalse(docs.exists('discord::Cooldown'))
        self.assertEqual(docs.member('discord::Error::Forbidden', 'status', {'structfield'}), 'discord::HTTPException::status')

    def test_without_rustdoc(self):
        (self.root / 'target/doc/discord/index.html').unlink()
        self.assertEqual({e['status'] for e in self.link().values()}, {'missing'})
        self.assertEqual(self.run_tool('check')[0], 0)

    def test_check(self):
        self.link()
        self.assertEqual(self.run_tool('check'), (0, 'parity check passed\n'))
        self.assertEqual(self.run_tool('check', '--strict')[0], 1)
        # CI has no reference source: the list in api.json is used.
        (self.root / 'reference').rename(self.root / 'moved')
        self.assertEqual(self.run_tool('check')[0], 0)
        self.assertEqual(self.run_tool('extract')[0], 2)
        (self.root / 'moved').rename(self.root / 'reference')
        # A new name in Python, then a removed test, then a removed Rust item.
        path = self.root / 'reference/discord_py-9.9/discord/abc.py'
        old = path.read_text(encoding='utf-8')
        path.write_text(old + '    def typing(self): ...\n', encoding='utf-8')
        code, out = self.run_tool('check')
        self.assertEqual(code, 1)
        self.assertIn('discord.abc.Messageable.typing: stale', out)
        path.write_text(old, encoding='utf-8')
        self.write('tests/all.rs', RUST['tests/all.rs'].replace('fn find_it', 'fn renamed'))
        self.assertIn('test tests/all.rs::find_it does not exist', self.run_tool('check')[1])
        self.write('tests/all.rs', RUST['tests/all.rs'])
        self.write('target/doc/discord/utils/index.html', '')
        self.assertIn('discord::utils::find is not in the rustdoc output', self.run_tool('check')[1])

    def test_check_rejects_hand_edits(self):
        self.link()
        path = self.root / 'parity/api.json'
        text = path.read_text(encoding='utf-8').replace('"status": "missing", "note": "no rust item"', '"status": "not_applicable"', 1)
        path.write_text(text, encoding='utf-8')
        code, out = self.run_tool('check')
        self.assertEqual(code, 1)
        self.assertIn('not_applicable without a reason', out)
        self.assertIn('stale', out)

    def test_overrides(self):
        self.write(
            'parity/overrides.toml',
            '''
[renamed."discord.Message"]
rust = "discord::MessageData"
reason = "A reason with enough words."
[renamed."discord.User.nick"]
rust = "discord::User::name"
reason = "A reason with enough words."
test = "tests/all.rs::types"
[renamed."discord.Colour"]
rust = "discord::Nowhere"
reason = "A reason with enough words."
[not_applicable]
"discord.utils.MISSING" = "A sentinel object, which Option replaces."
"discord.ChannelType.*" = "Members of something that is gone."
[tests]
"discord.Intents.guilds" = "tests/all.rs::types"
"discord.Intents.members" = "tests/all.rs::gone"
''',
        )
        entries = self.link()
        self.assertEqual(entries['discord.User.nick']['status'], 'renamed')
        self.assertEqual(entries['discord.utils.MISSING']['reason'], 'A sentinel object, which Option replaces.')
        self.assertEqual(entries['discord.ChannelType.text']['status'], 'not_applicable')
        self.assertNotEqual(entries['discord.ChannelType']['status'], 'not_applicable')
        self.assertEqual(entries['discord.Message.jump_url']['rust'], 'discord::MessageData::jump_url')
        self.assertIn('discord::Nowhere not found', entries['discord.Colour']['note'])
        self.assertEqual(entries['discord.Intents.guilds']['status'], 'done')
        self.assertIn('gone not found', entries['discord.Intents.members']['note'])
        self.assertEqual(self.run_tool('check')[0], 0)

    def test_bad_overrides(self):
        self.write(
            'parity/overrides.toml',
            '''
[renamed."discord.User"]
rust = "discord::X"
[not_applicable]
"discord.Nope" = "A reason with enough words."
"discord.Nope.*" = "A reason with enough words."
"discord.Message" = ""
"discord.Color" = "This one is rarely used by bots."
"discord.Intents" = "It would be too hard to port."
"discord.User" = "This is simply not needed here."
[tests]
"discord.Gone" = "tests/all.rs::types"
''',
        )
        code, out = self.run_tool('link')
        self.assertEqual(code, 2)
        for text in (
            'discord.Nope: unknown id',
            'discord.Nope.*: unknown id',
            'discord.Message: the reason is empty',
            '"rarely used" is not a reason',
            '"too hard" is not a reason',
            '"not needed" is not a reason',
            'discord.User: the reason is empty',
            'discord.User: both renamed and not_applicable',
            'discord.Gone: unknown id in [tests]',
        ):
            self.assertIn(text, out)

    def test_differences(self):
        entry = {'id': 'discord.User.x', 'kind': 'attribute', 'reason': 'because'}
        text = parity.differences({'version': '1', 'entries': [
            entry | {'status': 'renamed', 'rust': 'discord::User::y'}, entry | {'id': 'discord.User.z', 'status': 'done'}]})
        self.assertIn('| `User.x` | `User::y` | because |', text)
        self.assertNotIn('User.z', text)

    def test_report(self):
        self.link()
        code, out = self.run_tool('report')
        self.assertEqual(code, 0)
        self.assertIn('enum member', out)
        out = self.run_tool('report', '--missing', 'discord.User')[1]
        self.assertEqual(out, 'discord.User [no rust item]: nick overridden\n2 missing\n')


if __name__ == '__main__':
    unittest.main()
