//! Override the target description XML specified by `Target::Arch`.
use crate::common::xml::XmlRequest;
use crate::target::Target;
use crate::target::TargetResult;

/// Target Extension - Override the target description XML specified by
/// `Target::Arch`.
///
/// _Note:_ Unless you're working with a particularly dynamic,
/// runtime-configurable target, it's unlikely that you'll need to implement
/// this extension.
pub trait TargetDescriptionXmlOverride: Target {
    /// Write a target's description XML file at the specified `annex`.
    ///
    /// The "root" `annex` will always be `b"target.xml"`, though advanced
    /// targets may choose to split `target.xml` into multiple files via the
    /// the `<xi:include href="other_file.xml"/>` XML tag. If the GDB client
    /// encounter any such tags, it will re-invoke this handler with `annex`
    /// specified to point to `b"other_file.xml"`.
    ///
    /// Refer to the
    /// [target_description_xml](crate::arch::Arch::target_description_xml)
    /// docs for more info.
    ///
    /// Write the full XML file via [`XmlRequest::raw_document`] — `gdbstub`
    /// handles chunked `qXfer` transfers automatically.
    fn target_description_xml(
        &mut self,
        annex: &[u8],
        xml: &mut XmlRequest<'_>,
    ) -> TargetResult<(), Self>;
}

define_ext!(
    TargetDescriptionXmlOverrideOps,
    TargetDescriptionXmlOverride
);
