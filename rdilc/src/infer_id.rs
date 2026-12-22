//! The id a block that says none gets from its name (dil_infer_id.h): the leading capitals lower-cased -- getPosts for GetPosts, urlCache for URLCache,
//! id for ID. The rule a .req and a .qry share.

pub fn infer_id(name: &str) -> String {
    let b = name.as_bytes();
    let run = b.iter().take_while(|c| c.is_ascii_uppercase()).count();
    if run == 0 {
        return name.into();
    }
    // The whole name is capitals (ID, URL): all of it is the acronym.
    let mut count = run;
    if run < b.len() && run > 1 && b[run].is_ascii_lowercase() {
        count = run - 1; // URLCache: the C begins the next word
    }
    let mut out = b.to_vec();
    for c in &mut out[..count] {
        *c = c.to_ascii_lowercase();
    }
    String::from_utf8(out).expect("only ASCII changed")
}
