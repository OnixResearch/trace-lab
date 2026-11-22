use std::borrow::Cow;

use preserves::reader::{NextToken, Reader};
use preserves::{Atom, BytesBinarySource, CompoundClass, PackedReader, ValueClass};

pub type Issue = &'static str;
pub type Result<T, E = Issue> = std::result::Result<T, E>;

/// Reads only the fixed grammar: no generic recursive decode of input values.
pub struct Packed<'a>(PackedReader<'a, BytesBinarySource<'a>>);

impl<'a> Packed<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(PackedReader::new(BytesBinarySource::new(bytes)))
    }

    pub fn record<T>(
        &mut self,
        tag: Issue,
        fields: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.open(CompoundClass::Record, tag)?;
        if !matches!(self.atom(tag)?, Atom::Symbol(actual) if actual == tag) {
            return Err(tag);
        }
        let value = fields(self)?;
        self.end(tag)?;
        Ok(value)
    }

    pub fn sequence<T>(
        &mut self,
        context: Issue,
        items: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.open(CompoundClass::Sequence, context)?;
        let value = items(self)?;
        self.end(context)?;
        Ok(value)
    }

    fn open(&mut self, shape: CompoundClass, context: Issue) -> Result<()> {
        let token = self.0.peek_class().map_err(|_| context)?;
        if !matches!(token, Some(NextToken::Value(ValueClass::Compound(actual))) if actual == shape)
        {
            return Err(context);
        }
        match shape {
            CompoundClass::Record => self.0.open_record(),
            CompoundClass::Sequence => self.0.open_sequence(),
            _ => return Err(context),
        }
        .map_err(|_| context)
    }

    fn end(&mut self, context: Issue) -> Result<()> {
        match self.0.peekend() {
            Ok(true) => Ok(()),
            _ => Err(context),
        }
    }

    pub fn finish(&mut self) -> Result<()> {
        match self.0.peek_class() {
            Ok(None) => Ok(()),
            _ => Err("trailing-capture-data"),
        }
    }

    fn atom(&mut self, context: Issue) -> Result<Atom<'a>> {
        if !matches!(
            self.0.peek_class(),
            Ok(Some(NextToken::Value(ValueClass::Atomic(_))))
        ) {
            return Err(context);
        }
        self.0.next_atom().map_err(|_| context)
    }

    pub fn text(&mut self, context: Issue) -> Result<Cow<'a, str>> {
        match self.atom(context)? {
            Atom::String(value) => Ok(value),
            _ => Err(context),
        }
    }

    pub fn number(&mut self, context: Issue) -> Result<u64> {
        match self.atom(context)? {
            Atom::SignedInteger(value) => value.as_ref().try_into().map_err(|_| context),
            _ => Err(context),
        }
    }

    pub fn reference(&mut self, context: Issue) -> Result<Cow<'a, str>> {
        let value = self.text(context)?;
        match value.strip_prefix("blake3:") {
            Some(hash) if is_digest(hash) => Ok(value),
            _ => Err(context),
        }
    }
}

pub fn is_digest(hash: &str) -> bool {
    hash.len() == blake3::OUT_LEN * 2
        && hash
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
