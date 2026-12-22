//! The C++ namespace `app` of api, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

/// C++: `app::User` (dil2rdil)
#[derive(Clone)]
pub struct User {
    pub id: i32,
    pub name: String,
    pub username: String,
    pub email: String,
    pub phone: String,
    pub website: String,
    pub city: String,
    pub company: String,
}

#[allow(unreachable_code)]
impl Default for User {
    fn default() -> Self {
        User {
            id: 0,
            name: String::new(),
            username: String::new(),
            email: String::new(),
            phone: String::new(),
            website: String::new(),
            city: String::new(),
            company: String::new(),
        }
    }
}

/// C++: `app::Post` (dil2rdil)
#[derive(Clone)]
pub struct Post {
    pub id: i32,
    pub userId: i32,
    pub title: String,
    pub body: String,
}

#[allow(unreachable_code)]
impl Default for Post {
    fn default() -> Self {
        Post {
            id: 0,
            userId: 0,
            title: String::new(),
            body: String::new(),
        }
    }
}

/// C++: `app::users` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn users(cx: &mut rdil_ui::Cx) -> rdil_ui::model::AppRows<'_, crate::app::User> {
    thread_local! {
        static M: rdil_ui::model::AppModelSlot<crate::app::User> = const { std::cell::Cell::new(None) };
    }
    return rdil_ui::model::app_model(cx, &M);
}

/// C++: `app::posts` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn posts(cx: &mut rdil_ui::Cx) -> rdil_ui::model::AppRows<'_, crate::app::Post> {
    thread_local! {
        static M: rdil_ui::model::AppModelSlot<crate::app::Post> = const { std::cell::Cell::new(None) };
    }
    return rdil_ui::model::app_model(cx, &M);
}

/// C++: `app::user_rows` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn user_rows(cx: &mut rdil_ui::Cx) -> Option<rdil_ui::model::ModelId<crate::app::User>> {
    return crate::app::users(cx).id();
}

/// C++: `app::post_rows` (dil2rdil)
#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
pub fn post_rows(cx: &mut rdil_ui::Cx) -> Option<rdil_ui::model::ModelId<crate::app::Post>> {
    return crate::app::posts(cx).id();
}
