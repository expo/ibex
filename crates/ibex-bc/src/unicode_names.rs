//! The names that `\p{...}` accepts for sets of code points. The compiler checks literals
//! with this list, and the VM finds the members by index.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — one list for the compiler and the VM

/// An index into the entries of a list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnicodeName {
    Property(usize),
    Script(usize),
    ScriptExtensions(usize),
}

/// Resolve the text between the braces. ECMAScript names match exactly.
pub fn resolve(expr: &str) -> Option<UnicodeName> {
    use UnicodeName::*;
    match expr.split_once('=') {
        None => find(PROPERTY_NAMES, expr).map(Property),
        Some(("General_Category" | "gc", value)) => find(PROPERTY_NAMES, value)
            .filter(|&i| i < CATEGORIES)
            .map(Property),
        Some(("Script" | "sc", value)) => find(SCRIPT_NAMES, value).map(Script),
        Some(("Script_Extensions" | "scx", value)) => {
            find(SCRIPT_NAMES, value).map(ScriptExtensions)
        }
        Some(_) => None,
    }
}

fn find(names: &str, name: &str) -> Option<usize> {
    names
        .split(';')
        .position(|entry| entry.split(' ').any(|n| n == name))
}

/// The number of entries in a list of names.
pub const fn count(names: &str) -> usize {
    let (names, mut i, mut n) = (names.as_bytes(), 0, 1);
    while i < names.len() {
        n += (names[i] == b';') as usize;
        i += 1;
    }
    n
}

/// General categories, which come first, then binary properties. Every accepted name of an
/// entry is separated by a space.
#[rustfmt::skip]
pub const PROPERTY_NAMES: &str = "\
    Sc Currency_Symbol;Sk Modifier_Symbol;Cc Control cntrl;Cf Format;Cs Surrogate;Co\x20\
    Private_Use;Mc Spacing_Mark;Me Enclosing_Mark;Pc Connector_Punctuation;Pd\x20\
    Dash_Punctuation;Pi Initial_Punctuation;Pf Final_Punctuation;Ps Open_Punctuation;Pe\x20\
    Close_Punctuation;Zs Space_Separator;Zl Line_Separator;Zp Paragraph_Separator;C Other;Cn\x20\
    Unassigned;L Letter;LC Cased_Letter;Ll Lowercase_Letter;Lm Modifier_Letter;Lo\x20\
    Other_Letter;Lt Titlecase_Letter;Lu Uppercase_Letter;M Mark Combining_Mark;Mn\x20\
    Nonspacing_Mark;N Number;Nd Decimal_Number digit;Nl Letter_Number;No Other_Number;P\x20\
    Punctuation punct;Po Other_Punctuation;S Symbol;Sm Math_Symbol;So Other_Symbol;Z\x20\
    Separator;Upper Uppercase;Lower Lowercase;IDS ID_Start;IDC ID_Continue;UIdeo\x20\
    Unified_Ideograph;Emoji;EPres Emoji_Presentation;ASCII;Any;Assigned;AHex ASCII_Hex_Digit;\
    Alpha Alphabetic;Bidi_C Bidi_Control;Bidi_M Bidi_Mirrored;Cased;CI Case_Ignorable;CWCF\x20\
    Changes_When_Casefolded;CWCM Changes_When_Casemapped;CWKCF Changes_When_NFKC_Casefolded;\
    CWL Changes_When_Lowercased;CWT Changes_When_Titlecased;CWU Changes_When_Uppercased;Dash;\
    Dep Deprecated;DI Default_Ignorable_Code_Point;Dia Diacritic;EBase Emoji_Modifier_Base;\
    EComp Emoji_Component;EMod Emoji_Modifier;Ext Extender;ExtPict Extended_Pictographic;\
    Gr_Base Grapheme_Base;Gr_Ext Grapheme_Extend;Hex Hex_Digit;Ideo Ideographic;IDSB\x20\
    IDS_Binary_Operator;IDST IDS_Trinary_Operator;Join_C Join_Control;LOE\x20\
    Logical_Order_Exception;Math;NChar Noncharacter_Code_Point;Pat_Syn Pattern_Syntax;Pat_WS\x20\
    Pattern_White_Space;QMark Quotation_Mark;Radical;RI Regional_Indicator;SD Soft_Dotted;\
    STerm Sentence_Terminal;Term Terminal_Punctuation;VS Variation_Selector;WSpace\x20\
    White_Space space;XIDC XID_Continue;XIDS XID_Start";

/// Entries of `PROPERTY_NAMES` that `General_Category=` accepts.
pub const CATEGORIES: usize = 38;

/// Scripts by index. The first is the default. `}` marks one that expressions cannot name.
#[rustfmt::skip]
pub const SCRIPT_NAMES: &str = "\
    Zzzz Unknown;Adlm Adlam;Aghb Caucasian_Albanian;Ahom;Arab Arabic;Armi Imperial_Aramaic;\
    Armn Armenian;Avst Avestan;Bali Balinese;Bamu Bamum;Bass Bassa_Vah;Batk Batak;Beng\x20\
    Bengali;Berf Beria_Erfe;Bhks Bhaiksuki;Bopo Bopomofo;Brah Brahmi;Brai Braille;Bugi\x20\
    Buginese;Buhd Buhid;Cakm Chakma;Cans Canadian_Aboriginal;Cari Carian;Cham;Cher Cherokee;\
    Chrs Chorasmian;Copt Coptic Qaac;Cpmn Cypro_Minoan;Cprt Cypriot;Cyrl Cyrillic;Deva\x20\
    Devanagari;Diak Dives_Akuru;Dogr Dogra;Dsrt Deseret;Dupl Duployan;Egyp\x20\
    Egyptian_Hieroglyphs;Elba Elbasan;Elym Elymaic;Ethi Ethiopic;Gara Garay;Geor Georgian;\
    Glag Glagolitic;Gong Gunjala_Gondi;Gonm Masaram_Gondi;Goth Gothic;Gran Grantha;Grek Greek;\
    Gujr Gujarati;Gukh Gurung_Khema;Guru Gurmukhi;Hang Hangul;Hani Han;Hano Hanunoo;Hatr\x20\
    Hatran;Hebr Hebrew;Hira Hiragana;Hluw Anatolian_Hieroglyphs;Hmng Pahawh_Hmong;Hmnp\x20\
    Nyiakeng_Puachue_Hmong;};Hung Old_Hungarian;Ital Old_Italic;Java Javanese;Kali Kayah_Li;\
    Kana Katakana;Kawi;Khar Kharoshthi;Khmr Khmer;Khoj Khojki;Kits Khitan_Small_Script;Knda\x20\
    Kannada;Krai Kirat_Rai;Kthi Kaithi;Lana Tai_Tham;Laoo Lao;Latn Latin;Lepc Lepcha;Limb\x20\
    Limbu;Lina Linear_A;Linb Linear_B;Lisu;Lyci Lycian;Lydi Lydian;Mahj Mahajani;Maka Makasar;\
    Mand Mandaic;Mani Manichaean;Marc Marchen;Medf Medefaidrin;Mend Mende_Kikakui;Merc\x20\
    Meroitic_Cursive;Mero Meroitic_Hieroglyphs;Mlym Malayalam;Modi;Mong Mongolian;Mroo Mro;\
    Mtei Meetei_Mayek;Mult Multani;Mymr Myanmar;Nagm Nag_Mundari;Nand Nandinagari;Narb\x20\
    Old_North_Arabian;Nbat Nabataean;Newa;Nkoo Nko;Nshu Nushu;Ogam Ogham;Olck Ol_Chiki;Onao\x20\
    Ol_Onal;Orkh Old_Turkic;Orya Oriya;Osge Osage;Osma Osmanya;Ougr Old_Uyghur;Palm Palmyrene;\
    Pauc Pau_Cin_Hau;Perm Old_Permic;Phag Phags_Pa;Phli Inscriptional_Pahlavi;Phlp\x20\
    Psalter_Pahlavi;Phnx Phoenician;Plrd Miao;Prti Inscriptional_Parthian;Rjng Rejang;Rohg\x20\
    Hanifi_Rohingya;Runr Runic;Samr Samaritan;Sarb Old_South_Arabian;Saur Saurashtra;Sgnw\x20\
    SignWriting;Shaw Shavian;Shrd Sharada;Sidd Siddham;Sidt Sidetic;Sind Khudawadi;Sinh\x20\
    Sinhala;Sogd Sogdian;Sogo Old_Sogdian;Sora Sora_Sompeng;Soyo Soyombo;Sund Sundanese;Sunu\x20\
    Sunuwar;Sylo Syloti_Nagri;Syrc Syriac;Tagb Tagbanwa;Takr Takri;Tale Tai_Le;Talu\x20\
    New_Tai_Lue;Taml Tamil;Tang Tangut;Tavt Tai_Viet;Tayo Tai_Yo;Telu Telugu;Tfng Tifinagh;\
    Tglg Tagalog;Thaa Thaana;Thai;Tibt Tibetan;Tirh Tirhuta;Tnsa Tangsa;Todr Todhri;Tols\x20\
    Tolong_Siki;Toto;Tutg Tulu_Tigalari;Ugar Ugaritic;Vaii Vai;Vith Vithkuqi;Wara Warang_Citi;\
    Wcho Wancho;Xpeo Old_Persian;Xsux Cuneiform;Yezi Yezidi;Yiii Yi;Zanb Zanabazar_Square;\
    Zinh Inherited Qaai;Zyyy Common";

#[test]
fn names_resolve_only_where_they_belong() {
    assert_eq!(resolve("Lu"), resolve("gc=Uppercase_Letter"));
    assert_eq!(resolve("sc=Zinh"), resolve("Script=Qaai"));
    assert_ne!(resolve("sc=Deva"), resolve("scx=Deva"));
    assert!(resolve("Initial_Punctuation").is_some());
    #[rustfmt::skip]
    let invalid = [
        "", "=", "gc=", "sc=", "gc=Alphabetic", "Latin", "lu", "sc=latin", "Script", "Block=Thai",
        "InThai", "Lu;Ll", "Lu Uppercase_Letter", "Lu=", "sc=Hrkt", "Other_Math", "RGI_Emoji",
    ];
    for expr in invalid {
        assert_eq!(resolve(expr), None, "{expr}");
    }
}
