//! Declarative macros shared by the whole crate.

/// Declares an integer enum that survives values this version does not know about.
///
/// `display name` prints like `str(ChannelType.text)` → `text`, `display qualified` prints like
/// `str(MessageType.reply)` → `MessageType.reply`, matching discord.py for each enum.
macro_rules! int_enum {
    ($(#[$m:meta])* display $style:ident; pub enum $name:ident {
        $( $(#[$vm:meta])* $v:ident = $n:literal => $py:literal ),* $(,)?
    } $(alias { $( $(#[$am:meta])* $a:ident = $t:ident ),* $(,)? })?) => {
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $( $(#[$vm])* $v, )*
            /// A value that this version of the library does not know about.
            Other(i32),
        }

        impl $name {
            /// Every known member, in definition order.
            pub const MEMBERS: &'static [Self] = &[$(Self::$v),*];
            $($( $(#[$am])* #[allow(non_upper_case_globals)] pub const $a: Self = Self::$t; )*)?

            /// Converts a raw Discord value, falling back to `Other`.
            pub const fn from_value(value: i32) -> Self {
                match value { $( $n => Self::$v, )* other => Self::Other(other) }
            }

            /// The raw value that Discord uses.
            pub const fn value(self) -> i32 {
                match self { $( Self::$v => $n, )* Self::Other(other) => other }
            }

            /// The name of the member, as spelled in discord.py.
            pub const fn name(self) -> &'static str {
                match self { $( Self::$v => $py, )* Self::Other(_) => "unknown" }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                if let Self::Other(value) = self { return write!(f, "unknown_{value}"); }
                int_enum!(@display $style f, $name, self)
            }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "<{}.{}: {}>", stringify!($name), self.name(), self.value())
            }
        }

        // Ordered by raw value; discord.py marks some of these enums as comparable.
        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<::std::cmp::Ordering> { Some(self.cmp(other)) }
        }
        impl Ord for $name {
            fn cmp(&self, other: &Self) -> ::std::cmp::Ordering { self.value().cmp(&other.value()) }
        }

        impl Default for $name {
            /// The value that Discord represents as 0.
            fn default() -> Self { Self::from_value(0) }
        }

        impl From<$name> for i32 { fn from(value: $name) -> i32 { value.value() } }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_i32(self.value()) }
        }
        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                $crate::internal::lenient_i32(d).map(Self::from_value)
            }
        }
    };
    (@display name $f:ident, $name:ident, $s:ident) => { $f.write_str($s.name()) };
    (@display qualified $f:ident, $name:ident, $s:ident) => { write!($f, "{}.{}", stringify!($name), $s.name()) };
}

/// Declares a string enum that survives values this version does not know about.
macro_rules! str_enum {
    ($(#[$m:meta])* display $style:ident; pub enum $name:ident {
        $( $(#[$vm:meta])* $v:ident = $s:literal => $py:literal ),* $(,)?
    } $(alias { $( $(#[$am:meta])* $a:ident = $t:ident ),* $(,)? })?) => {
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $( $(#[$vm])* $v, )*
            /// A value that this version of the library does not know about.
            Other(&'static str),
        }

        impl $name {
            /// Every known member, in definition order.
            pub const MEMBERS: &'static [Self] = &[$(Self::$v),*];
            $($( $(#[$am])* #[allow(non_upper_case_globals)] pub const $a: Self = Self::$t; )*)?

            /// Converts a raw Discord value, falling back to `Other`.
            pub fn from_value(value: &str) -> Self {
                match value { $( $s => Self::$v, )* other => Self::Other($crate::internal::intern(other)) }
            }

            /// The raw value that Discord uses.
            pub const fn value(self) -> &'static str {
                match self { $( Self::$v => $s, )* Self::Other(other) => other }
            }

            /// The name of the member, as spelled in discord.py.
            pub const fn name(self) -> &'static str {
                match self { $( Self::$v => $py, )* Self::Other(_) => "unknown" }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                if let Self::Other(value) = self { return f.write_str(value); }
                str_enum!(@display $style f, $name, self)
            }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "<{}.{}: {:?}>", stringify!($name), self.name(), self.value())
            }
        }

        impl Default for $name {
            /// The first member.
            fn default() -> Self { Self::MEMBERS[0] }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(self.value()) }
        }
        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let raw = <::std::borrow::Cow<'de, str> as ::serde::Deserialize>::deserialize(d)?;
                Ok(Self::from_value(&raw))
            }
        }
    };
    (@display value $f:ident, $name:ident, $s:ident) => { $f.write_str($s.value()) };
    (@display name $f:ident, $name:ident, $s:ident) => { $f.write_str($s.name()) };
    (@display qualified $f:ident, $name:ident, $s:ident) => { write!($f, "{}.{}", stringify!($name), $s.name()) };
}

/// Declares a set of bit flags as a struct of public `bool` fields.
///
/// Models store the raw integer and build one of these on demand. Bits this version does not know
/// about are carried through unchanged.
macro_rules! flags {
    ($(#[$m:meta])* $(@$inverted:ident)? pub struct $name:ident {
        $( $(#[$fm:meta])* $f:ident = $bit:literal ),* $(,)?
    } $(alias { $( $(#[$am:meta])* $a:ident / $get:ident / $set:ident = $mask:literal ),* $(,)? })?) => {
        $(#[$m])*
        #[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
        pub struct $name {
            $( $(#[$fm])* pub $f: bool, )*
            #[doc(hidden)]
            pub __unknown: u64,
        }

        impl $name {
            /// The flag names and their bits, in definition order.
            pub const VALID_FLAGS: &'static [(&'static str, u64)] = &[$((stringify!($f), 1 << $bit)),*];
            #[allow(dead_code)]
            pub(crate) const KNOWN: u64 = 0 $(| (1 << $bit))*;

            #[allow(dead_code)]
            const fn from_bits(bits: u64) -> Self {
                Self { $( $f: bits & (1 << $bit) != 0, )* __unknown: bits & !Self::KNOWN }
            }
            #[allow(dead_code)]
            const fn bits(&self) -> u64 {
                self.__unknown $(| ((self.$f as u64) << $bit))*
            }

            flags!(@value $($inverted)?);

            $( $(#[$fm])* #[must_use] pub const fn $f(mut self, value: bool) -> Self { self.$f = value; self } )*
            $($(
                $(#[$am])* #[must_use]
                pub const fn $a(mut self, value: bool) -> Self { self.$set(value); self }
                $(#[$am])*
                pub const fn $get(&self) -> bool { self.bits() & $mask == $mask }
                $(#[$am])*
                pub const fn $set(&mut self, value: bool) {
                    let bits = self.bits();
                    *self = Self::from_bits(if value { bits | $mask } else { bits & !$mask });
                }
            )*)?

            /// Iterates over `(name, value)` pairs. Aliases are left out.
            pub fn iter(&self) -> impl Iterator<Item = (&'static str, bool)> + use<> {
                [$((stringify!($f), self.$f)),*].into_iter()
            }

            /// Whether any flag is set.
            pub const fn any(&self) -> bool { self.bits() != 0 }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "<{} value={}>", stringify!($name), self.value())
            }
        }
        impl ::std::ops::BitOr for $name { type Output = Self; fn bitor(self, o: Self) -> Self { Self::from_bits(self.bits() | o.bits()) } }
        impl ::std::ops::BitAnd for $name { type Output = Self; fn bitand(self, o: Self) -> Self { Self::from_bits(self.bits() & o.bits()) } }
        impl ::std::ops::BitXor for $name { type Output = Self; fn bitxor(self, o: Self) -> Self { Self::from_bits(self.bits() ^ o.bits()) } }
        impl ::std::ops::Not for $name { type Output = Self; fn not(self) -> Self { Self::from_bits(self.bits() ^ Self::KNOWN) } }
        impl ::std::ops::BitOrAssign for $name { fn bitor_assign(&mut self, o: Self) { *self = *self | o; } }
        impl ::std::ops::BitAndAssign for $name { fn bitand_assign(&mut self, o: Self) { *self = *self & o; } }
        impl ::std::ops::BitXorAssign for $name { fn bitxor_assign(&mut self, o: Self) { *self = *self ^ o; } }
    };
    (@value) => {
        /// Builds the flags from the raw integer that Discord uses.
        pub const fn from_value(value: u64) -> Self { Self::from_bits(value) }
        /// The raw integer that Discord uses.
        pub const fn value(&self) -> u64 { self.bits() }
    };
    (@value inverted) => {
        /// Builds the flags from the raw integer that Discord uses. A set bit means "off" on the wire.
        pub const fn from_value(value: u64) -> Self { Self::from_bits(value ^ Self::KNOWN) }
        /// The raw integer that Discord uses. A set bit means "off" on the wire.
        pub const fn value(&self) -> u64 { self.bits() ^ Self::KNOWN }
    };
}

/// Declares a request builder: a struct whose methods are discord.py's keyword arguments and which
/// runs when awaited. The type must have an `async fn run(self) -> Result<Output>`.
///
/// With `=> stream T`, the type needs a `fn stream(self) -> AsyncIterator<T>` instead, and awaiting it
/// collects everything into a `Vec`.
///
/// Setter kinds: `[set] T` takes a `T`, `[into] T` takes `impl Into<T>`, `[nullable] T` also takes
/// `None` to clear the value, `[list] T` takes any iterator of `impl Into<T>`, `[id] u64` takes anything
/// with an ID and `[ids] u64` takes any iterator of those.
macro_rules! builder {
    ($(#[$m:meta])* pub struct $name:ident => stream $out:ty { $($body:tt)* }) => {
        builder!(@struct [$(#[$m])*] $name { $($body)* });
        impl ::std::future::IntoFuture for $name {
            type Output = $crate::Result<Vec<$out>>;
            type IntoFuture = $crate::internal::BoxFuture<'static, Self::Output>;
            fn into_future(self) -> Self::IntoFuture { Box::pin(self.stream().flatten()) }
        }
    };
    ($(#[$m:meta])* pub struct $name:ident => $out:ty { $($body:tt)* }) => {
        builder!(@struct [$(#[$m])*] $name { $($body)* });
        impl ::std::future::IntoFuture for $name {
            type Output = $crate::Result<$out>;
            type IntoFuture = $crate::internal::BoxFuture<'static, Self::Output>;
            fn into_future(self) -> Self::IntoFuture { Box::pin(self.run()) }
        }
    };
    (@struct [$($m:tt)*] $name:ident {
        [$($cap:ident : $capty:ty),* $(,)?] $(,)?
        $( $(#[$fm:meta])* $f:ident : [$kind:ident] $t:ty ),* $(,)?
    }) => {
        $($m)*
        #[must_use = "a request does nothing until it is awaited"]
        pub struct $name {
            $( pub(crate) $cap: $capty, )*
            $( pub(crate) $f: Option<builder!(@ty $kind $t)>, )*
        }

        #[allow(clippy::too_many_arguments)]
        impl $name {
            pub(crate) fn new($($cap: $capty),*) -> Self { Self { $($cap,)* $($f: None,)* } }
            $( builder!(@setter $kind, [$(#[$fm])*], $f, $t); )*
        }
    };
    (@ty set $t:ty) => { $t };
    (@ty into $t:ty) => { $t };
    (@ty nullable $t:ty) => { Option<$t> };
    (@ty nullable_id $t:ty) => { Option<u64> };
    (@ty list $t:ty) => { Vec<$t> };
    (@ty id $t:ty) => { $t };
    (@ty ids $t:ty) => { Vec<$t> };
    (@setter set, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: $t) -> Self { self.$f = Some($f); self } };
    (@setter into, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: impl Into<$t>) -> Self { self.$f = Some($f.into()); self } };
    (@setter nullable, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: impl $crate::utils::IntoNullable<$t>) -> Self { self.$f = Some($f.into_nullable()); self } };
    (@setter nullable_id, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: impl $crate::utils::IntoNullableId<$t>) -> Self { self.$f = Some($f.into_nullable_id()); self } };
    (@setter list, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: impl IntoIterator<Item = impl Into<$t>>) -> Self { self.$f = Some($f.into_iter().map(Into::into).collect()); self } };
    (@setter id, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: impl $crate::abc::Snowflake) -> Self { self.$f = Some($f.id()); self } };
    (@setter ids, [$($a:tt)*], $f:ident, $t:ty) => { $($a)* pub fn $f(mut self, $f: impl IntoIterator<Item = impl $crate::abc::Snowflake>) -> Self { self.$f = Some($f.into_iter().map(|object| object.id()).collect()); self } };
}

/// Gives a builder with a `params: MessageParams` field the keyword arguments that it supports:
/// `message_setters!(SendMessage: tts, embed, file, view);`
macro_rules! message_setters {
    ($name:ident: $($setter:ident),* $(,)?) => { impl $name { $( message_setters!(@$setter); )* } };
    (@content) => {
        /// Sets the text. Pass `None` to remove it.
        pub fn content(mut self, content: impl $crate::utils::IntoNullable<String>) -> Self {
            self.params.content = Some(content.into_nullable()); self
        }
    };
    (@tts) => {
        /// Reads the message aloud.
        pub fn tts(mut self, tts: bool) -> Self { self.params.tts = tts; self }
    };
    (@embed) => {
        /// Adds an embed. Can be called up to ten times.
        pub fn embed(mut self, embed: $crate::Embed) -> Self {
            self.params.embeds.get_or_insert_default().push(embed); self
        }
    };
    (@edit_embed) => {
        /// Replaces the embeds with this one. Pass `None` to remove them all.
        pub fn embed(mut self, embed: impl $crate::utils::IntoNullable<$crate::Embed>) -> Self {
            self.params.embeds = Some(embed.into_nullable().into_iter().collect()); self
        }
    };
    (@embeds) => {
        /// Sets the embeds, at most ten.
        pub fn embeds(mut self, embeds: impl IntoIterator<Item = $crate::Embed>) -> Self {
            self.params.embeds = Some(embeds.into_iter().collect()); self
        }
    };
    (@file) => {
        /// Uploads a file. Can be called up to ten times.
        pub fn file(mut self, file: $crate::File) -> Self { self.params.add_file(file); self }
    };
    (@files) => {
        /// Uploads several files, at most ten.
        pub fn files(mut self, files: impl IntoIterator<Item = $crate::File>) -> Self {
            for file in files { self.params.add_file(file); }
            self
        }
    };
    (@attachments) => {
        /// Sets which attachments the message has: existing ones to keep, new files, or both. Those left
        /// out are removed.
        pub fn attachments(
            mut self,
            attachments: impl IntoIterator<Item = impl Into<$crate::AttachmentOrFile>>,
        ) -> Self {
            self.params.attachments = Some(attachments.into_iter().map(Into::into).collect()); self
        }
    };
    (@reference) => {
        /// Refers to a [`Message`](crate::Message), [`PartialMessage`](crate::PartialMessage) or
        /// [`MessageReference`](crate::MessageReference), which makes this a reply to it.
        pub fn reference(mut self, reference: impl $crate::ToMessageReference) -> Self {
            self.params.reference = Some(reference.to_message_reference_dict()); self
        }
    };
    (@poll) => {
        /// Adds a [`Poll`](crate::Poll).
        pub fn poll(mut self, poll: $crate::Poll) -> Self { self.params.poll = Some(poll); self }
    };
    (@suppress) => {
        /// Hides or shows the embeds of the message. Needs the `manage_messages` permission if the message
        /// is not from the bot.
        pub fn suppress(mut self, suppress: bool) -> Self {
            self.params.flags_mut().suppress_embeds = suppress; self
        }
    };
    (@view) => {
        /// Adds a view with components. When editing, `None::<AnyView>` removes it.
        pub fn view(mut self, view: impl $crate::ui::IntoView) -> Self {
            self.params.view = Some(view.into_view()); self
        }
    };
    (@allowed_mentions) => {
        /// Controls who is notified. Combined with the client's default.
        pub fn allowed_mentions(mut self, allowed_mentions: $crate::AllowedMentions) -> Self {
            self.params.allowed_mentions = Some(allowed_mentions); self
        }
    };
    (@suppress_embeds) => {
        /// Hides the previews of links in the message.
        pub fn suppress_embeds(mut self, suppress_embeds: bool) -> Self {
            self.params.flags_mut().suppress_embeds = suppress_embeds; self
        }
    };
    (@silent) => {
        /// Sends the message without a push notification or sound.
        pub fn silent(mut self, silent: bool) -> Self {
            self.params.flags_mut().suppress_notifications = silent; self
        }
    };
    (@delete_after) => {
        /// Deletes the message after a while, ignoring any error from that.
        pub fn delete_after(mut self, delete_after: ::std::time::Duration) -> Self {
            self.params.delete_after = Some(delete_after); self
        }
    };
    (@nonce) => {
        /// Sets a value that Discord sends back, and that it uses to drop duplicates.
        pub fn nonce(mut self, nonce: impl ToString) -> Self {
            self.params.nonce = Some(nonce.to_string()); self
        }
    };
    (@mention_author) => {
        /// Whether a reply notifies the author of the original message.
        pub fn mention_author(mut self, mention_author: bool) -> Self {
            self.params.mention_author = Some(mention_author); self
        }
    };
    (@stickers) => {
        /// Adds stickers, at most three.
        pub fn stickers(mut self, stickers: impl IntoIterator<Item = impl $crate::abc::Snowflake>) -> Self {
            self.params.stickers = Some(stickers.into_iter().map(|s| s.id()).collect()); self
        }
    };
}

/// Implements the traits every model handle shares: field access to its data, identity by ID, and
/// `abc::Snowflake`. `handle!(Role => RoleData)` expects a `data: Arc<RoleData>` field.
macro_rules! handle {
    ($name:ident => $data:ty) => {
        impl ::std::ops::Deref for $name {
            type Target = $data;
            fn deref(&self) -> &$data { &self.data }
        }
        handle!(@id $name);
    };
    (@id $name:ident) => {
        impl PartialEq for $name { fn eq(&self, other: &Self) -> bool { self.id == other.id } }
        impl Eq for $name {}
        impl ::std::hash::Hash for $name { fn hash<H: ::std::hash::Hasher>(&self, state: &mut H) { self.id.hash(state); } }
        impl $crate::abc::Snowflake for $name { fn id(&self) -> u64 { self.id } }
    };
}

/// Builds a [`Route`](crate::http::Route): `route!(GET "/channels/{channel_id}", channel_id)`.
macro_rules! route {
    ($method:ident $path:literal $(, $k:ident $(= $v:expr)?)* $(; $metadata:expr)?) => {{
        #[allow(unused_mut)]
        let mut route = $crate::http::Route::new(::reqwest::Method::$method, $path);
        $( route.param(stringify!($k), &route!(@value $k $(= $v)?)); )*
        $( route.metadata = $metadata; )?
        route
    }};
    (@value $k:ident) => { $k };
    (@value $k:ident = $v:expr) => { $v };
}
