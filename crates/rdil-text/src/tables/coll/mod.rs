//! The languages with a collation tailoring (tools/unicode/gen_collate.py); the rest
//! use the root. Each is its own module: an app links the ones it lists.

pub mod ar;
pub mod bg;
pub mod bn;
pub mod cs;
pub mod da;
pub mod el;
pub mod es;
pub mod et;
pub mod fa;
pub mod fi;
pub mod fil;
pub mod he;
pub mod hi;
pub mod hr;
pub mod hu;
pub mod ko;
pub mod lt;
pub mod lv;
pub mod mr;
pub mod nb;
pub mod ne;
pub mod pl;
pub mod ro;
pub mod ru;
pub mod sk;
pub mod sl;
pub mod sr;
pub mod sv;
pub mod ta;
pub mod te;
pub mod th;
pub mod tr;
pub mod uk;
pub mod ur;
pub mod vi;

/// Every tailoring: for tests and tools. An app names the ones it lists instead, so it
/// links only those.
pub static ALL: [&crate::collate::Tailoring; 35] = [&ar::TAILORING, &bg::TAILORING, &bn::TAILORING, &cs::TAILORING, &da::TAILORING, &el::TAILORING, &es::TAILORING, &et::TAILORING, &fa::TAILORING, &fi::TAILORING, &fil::TAILORING, &he::TAILORING, &hi::TAILORING, &hr::TAILORING, &hu::TAILORING, &ko::TAILORING, &lt::TAILORING, &lv::TAILORING, &mr::TAILORING, &nb::TAILORING, &ne::TAILORING, &pl::TAILORING, &ro::TAILORING, &ru::TAILORING, &sk::TAILORING, &sl::TAILORING, &sr::TAILORING, &sv::TAILORING, &ta::TAILORING, &te::TAILORING, &th::TAILORING, &tr::TAILORING, &uk::TAILORING, &ur::TAILORING, &vi::TAILORING];
