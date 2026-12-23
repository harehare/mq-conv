#[cfg(feature = "asciidoc")]
pub mod asciidoc;
#[cfg(feature = "audio")]
pub mod audio;
#[cfg(any(
    feature = "word",
    feature = "powerpoint",
    feature = "excel",
    feature = "epub",
    feature = "opendocument"
))]
pub mod docprops;
#[cfg(feature = "eml")]
pub mod eml;
#[cfg(feature = "epub")]
pub mod epub;
#[cfg(feature = "excel")]
pub mod excel;
#[cfg(feature = "image")]
pub mod image;
#[cfg(feature = "ipynb")]
pub mod ipynb;
#[cfg(feature = "markdown_asciidoc")]
pub mod markdown_asciidoc;
#[cfg(feature = "markdown_docx")]
pub mod markdown_docx;
#[cfg(feature = "markdown_epub_out")]
pub mod markdown_epub_out;
#[cfg(feature = "markdown_html")]
pub mod markdown_html;
#[cfg(feature = "markdown_json_ast")]
pub mod markdown_json_ast;
#[cfg(feature = "markdown_latex")]
pub mod markdown_latex;
#[cfg(feature = "markdown_org")]
pub mod markdown_org;
#[cfg(feature = "markdown_pdf")]
pub mod markdown_pdf;
#[cfg(feature = "markdown_rst")]
pub mod markdown_rst;
#[cfg(feature = "markdown_text")]
pub mod markdown_text;
pub mod media;
#[cfg(feature = "mediawiki")]
pub mod mediawiki;
#[cfg(feature = "mobi")]
pub mod mobi;
#[cfg(feature = "ocr")]
pub mod ocr;
#[cfg(feature = "opendocument")]
pub mod opendocument;
#[cfg(feature = "org")]
pub mod org;
#[cfg(feature = "pdf")]
pub mod pdf;
#[cfg(feature = "powerpoint")]
pub mod powerpoint;
#[cfg(feature = "rst")]
pub mod rst;
#[cfg(feature = "rtf")]
pub mod rtf;
#[cfg(feature = "sqlite")]
pub mod sqlite;
#[cfg(feature = "tar")]
pub mod tar;
#[cfg(feature = "video")]
pub mod video;
#[cfg(feature = "word")]
pub mod word;
#[cfg(any(
    feature = "word",
    feature = "powerpoint",
    feature = "excel",
    feature = "epub",
    feature = "opendocument"
))]
pub mod xmlutil;
#[cfg(feature = "zip")]
pub mod zip;
#[cfg(any(
    feature = "word",
    feature = "powerpoint",
    feature = "excel",
    feature = "epub",
    feature = "opendocument"
))]
pub mod zipguard;

use crate::converter::Converter;
use crate::detect::Format;

pub fn get_converter(format: Format) -> crate::error::Result<Box<dyn Converter>> {
    match format {
        #[cfg(feature = "excel")]
        Format::Excel => Ok(Box::new(excel::ExcelConverter)),
        #[cfg(not(feature = "excel"))]
        Format::Excel => Err(crate::error::Error::FeatureDisabled("excel".into())),

        #[cfg(feature = "pdf")]
        Format::Pdf => Ok(Box::new(pdf::PdfConverter)),
        #[cfg(not(feature = "pdf"))]
        Format::Pdf => Err(crate::error::Error::FeatureDisabled("pdf".into())),

        #[cfg(feature = "powerpoint")]
        Format::PowerPoint => Ok(Box::new(powerpoint::PowerPointConverter)),
        #[cfg(not(feature = "powerpoint"))]
        Format::PowerPoint => Err(crate::error::Error::FeatureDisabled("powerpoint".into())),

        #[cfg(feature = "word")]
        Format::Word => Ok(Box::new(word::WordConverter)),
        #[cfg(not(feature = "word"))]
        Format::Word => Err(crate::error::Error::FeatureDisabled("word".into())),

        #[cfg(feature = "image")]
        Format::Image => Ok(Box::new(image::ImageConverter)),
        #[cfg(not(feature = "image"))]
        Format::Image => Err(crate::error::Error::FeatureDisabled("image".into())),

        #[cfg(feature = "eml")]
        Format::Eml => Ok(Box::new(eml::EmlConverter)),
        #[cfg(not(feature = "eml"))]
        Format::Eml => Err(crate::error::Error::FeatureDisabled("eml".into())),

        #[cfg(feature = "opendocument")]
        Format::Odt => Ok(Box::new(opendocument::OdtConverter)),
        #[cfg(not(feature = "opendocument"))]
        Format::Odt => Err(crate::error::Error::FeatureDisabled("opendocument".into())),

        #[cfg(feature = "opendocument")]
        Format::Odp => Ok(Box::new(opendocument::OdpConverter)),
        #[cfg(not(feature = "opendocument"))]
        Format::Odp => Err(crate::error::Error::FeatureDisabled("opendocument".into())),

        #[cfg(feature = "ipynb")]
        Format::Ipynb => Ok(Box::new(ipynb::IpynbConverter)),
        #[cfg(not(feature = "ipynb"))]
        Format::Ipynb => Err(crate::error::Error::FeatureDisabled("ipynb".into())),

        #[cfg(feature = "rtf")]
        Format::Rtf => Ok(Box::new(rtf::RtfConverter)),
        #[cfg(not(feature = "rtf"))]
        Format::Rtf => Err(crate::error::Error::FeatureDisabled("rtf".into())),

        #[cfg(feature = "zip")]
        Format::Zip => Ok(Box::new(zip::ZipConverter)),
        #[cfg(not(feature = "zip"))]
        Format::Zip => Err(crate::error::Error::FeatureDisabled("zip".into())),

        #[cfg(feature = "epub")]
        Format::Epub => Ok(Box::new(epub::EpubConverter)),
        #[cfg(not(feature = "epub"))]
        Format::Epub => Err(crate::error::Error::FeatureDisabled("epub".into())),

        #[cfg(feature = "mobi")]
        Format::Mobi => Ok(Box::new(mobi::MobiConverter)),
        #[cfg(not(feature = "mobi"))]
        Format::Mobi => Err(crate::error::Error::FeatureDisabled("mobi".into())),

        #[cfg(feature = "audio")]
        Format::Audio => Ok(Box::new(audio::AudioConverter)),
        #[cfg(not(feature = "audio"))]
        Format::Audio => Err(crate::error::Error::FeatureDisabled("audio".into())),

        #[cfg(feature = "sqlite")]
        Format::Sqlite => Ok(Box::new(sqlite::SqliteConverter)),
        #[cfg(not(feature = "sqlite"))]
        Format::Sqlite => Err(crate::error::Error::FeatureDisabled("sqlite".into())),

        #[cfg(feature = "tar")]
        Format::Tar => Ok(Box::new(tar::TarConverter)),
        #[cfg(not(feature = "tar"))]
        Format::Tar => Err(crate::error::Error::FeatureDisabled("tar".into())),

        #[cfg(feature = "video")]
        Format::Video => Ok(Box::new(video::VideoConverter)),
        #[cfg(not(feature = "video"))]
        Format::Video => Err(crate::error::Error::FeatureDisabled("video".into())),

        #[cfg(feature = "ocr")]
        Format::Ocr => Ok(Box::new(ocr::OcrConverter::default())),
        #[cfg(not(feature = "ocr"))]
        Format::Ocr => Err(crate::error::Error::FeatureDisabled("ocr".into())),

        #[cfg(feature = "markdown_docx")]
        Format::MarkdownDocx => Ok(Box::new(markdown_docx::MarkdownDocxConverter)),
        #[cfg(not(feature = "markdown_docx"))]
        Format::MarkdownDocx => Err(crate::error::Error::FeatureDisabled("markdown-docx".into())),

        #[cfg(feature = "markdown_html")]
        Format::MarkdownHtml => Ok(Box::new(markdown_html::MarkdownHtmlConverter)),
        #[cfg(not(feature = "markdown_html"))]
        Format::MarkdownHtml => Err(crate::error::Error::FeatureDisabled("markdown-html".into())),

        #[cfg(feature = "markdown_text")]
        Format::MarkdownText => Ok(Box::new(markdown_text::MarkdownTextConverter)),
        #[cfg(not(feature = "markdown_text"))]
        Format::MarkdownText => Err(crate::error::Error::FeatureDisabled("markdown-text".into())),

        #[cfg(feature = "markdown_latex")]
        Format::MarkdownLatex => Ok(Box::new(markdown_latex::MarkdownLatexConverter)),
        #[cfg(not(feature = "markdown_latex"))]
        Format::MarkdownLatex => Err(crate::error::Error::FeatureDisabled(
            "markdown-latex".into(),
        )),

        #[cfg(feature = "markdown_rst")]
        Format::MarkdownRst => Ok(Box::new(markdown_rst::MarkdownRstConverter)),
        #[cfg(not(feature = "markdown_rst"))]
        Format::MarkdownRst => Err(crate::error::Error::FeatureDisabled("markdown-rst".into())),

        #[cfg(feature = "markdown_asciidoc")]
        Format::MarkdownAsciidoc => Ok(Box::new(markdown_asciidoc::MarkdownAsciidocConverter)),
        #[cfg(not(feature = "markdown_asciidoc"))]
        Format::MarkdownAsciidoc => Err(crate::error::Error::FeatureDisabled(
            "markdown-asciidoc".into(),
        )),

        #[cfg(feature = "markdown_org")]
        Format::MarkdownOrg => Ok(Box::new(markdown_org::MarkdownOrgConverter)),
        #[cfg(not(feature = "markdown_org"))]
        Format::MarkdownOrg => Err(crate::error::Error::FeatureDisabled("markdown-org".into())),

        #[cfg(feature = "markdown_pdf")]
        Format::MarkdownPdf => Ok(Box::new(markdown_pdf::MarkdownPdfConverter)),
        #[cfg(not(feature = "markdown_pdf"))]
        Format::MarkdownPdf => Err(crate::error::Error::FeatureDisabled("markdown-pdf".into())),

        #[cfg(feature = "markdown_epub_out")]
        Format::MarkdownEpub => Ok(Box::new(markdown_epub_out::MarkdownEpubConverter)),
        #[cfg(not(feature = "markdown_epub_out"))]
        Format::MarkdownEpub => Err(crate::error::Error::FeatureDisabled("markdown-epub".into())),

        #[cfg(feature = "markdown_json_ast")]
        Format::MarkdownJsonAst => Ok(Box::new(markdown_json_ast::MarkdownJsonAstConverter)),
        #[cfg(not(feature = "markdown_json_ast"))]
        Format::MarkdownJsonAst => Err(crate::error::Error::FeatureDisabled(
            "markdown-json-ast".into(),
        )),

        #[cfg(feature = "rst")]
        Format::Rst => Ok(Box::new(rst::RstConverter)),
        #[cfg(not(feature = "rst"))]
        Format::Rst => Err(crate::error::Error::FeatureDisabled("rst".into())),

        #[cfg(feature = "org")]
        Format::Org => Ok(Box::new(org::OrgConverter)),
        #[cfg(not(feature = "org"))]
        Format::Org => Err(crate::error::Error::FeatureDisabled("org".into())),

        #[cfg(feature = "mediawiki")]
        Format::MediaWiki => Ok(Box::new(mediawiki::MediaWikiConverter)),
        #[cfg(not(feature = "mediawiki"))]
        Format::MediaWiki => Err(crate::error::Error::FeatureDisabled("mediawiki".into())),

        #[cfg(feature = "asciidoc")]
        Format::Asciidoc => Ok(Box::new(asciidoc::AsciidocConverter)),
        #[cfg(not(feature = "asciidoc"))]
        Format::Asciidoc => Err(crate::error::Error::FeatureDisabled("asciidoc".into())),
    }
}

#[cfg(feature = "ocr")]
pub fn get_ocr_converter(lang: impl Into<String>) -> Box<dyn Converter> {
    Box::new(ocr::OcrConverter { lang: lang.into() })
}
