# 8. JSON: rdil_json

**Module:** `rdil-json` — read, build and write JSON. **Switch it on:** add
`rdil-json = "1"` to the app's `[dependencies]`.

JSON is the text format most web APIs speak:
`{"name": "Ada", "age": 36, "tags": ["math", "code"]}`. `rdil_json` turns that
text into a value your Rust can read, and builds values to send.

## One type for everything: Value

An `rdil_json::Value` can hold any piece of JSON: nothing (`null`), `true` or
`false`, a number, a string, an array `[ ]` or an object `{ }`. You read inside
it with `[ ]`, the way you would read a map:

```rust
fn read_person(text: &str) {
    let person = match rdil_json::parse(text) {
        Ok(v) => v,
        Err(err) => {
            println!("bad JSON: {}", err.summary()); // "1:17: expected ',' or '}'"
            return;
        }
    };

    let name = person["name"].to_str("");                     // "Ada"
    let age = person["age"].to_int(0);                        // 36
    let city = person["address"]["city"].to_str("unknown");

    for tag in person["tags"].elements() {
        println!("tag: {}", tag.to_str(""));
    }

    println!("{name}, {age}, {city}");
}
```

## Reading never fails

This is the friendliest thing about `rdil_json`: reading something that is not
there does not panic, and does not need checking first. It gives you the
default you ask for:

- `person["phone"].to_str("")` is `""` if there is no `phone`.
- `person["address"]["city"].to_str("unknown")` is `"unknown"` if there is
  no `address`, or no `city` in it, or it is a number instead of text.
- `person["age"].to_int(-1)` is `-1` if `age` is missing or not a number.

To ask whether something is there: `person.has("phone")`, or
`person["phone"].is_null()`.

`[ ]` only reads. Building is done with `set` (a member of an object) and `push` (an
element of an array), below.

## Building JSON to send

```rust
fn make_order() -> String {
    let mut extras = rdil_json::array();
    extras.push("milk".into()).push("sugar".into());
    let mut customer = rdil_json::object();
    customer.set("name", "Ada".into());

    let mut order = rdil_json::object();
    order
        .set("item", "coffee".into())
        .set("quantity", 2.into())
        .set("paid", true.into())
        .set("extras", extras)
        .set("customer", customer);

    order.dump()    // {"item":"coffee","quantity":2,"paid":true,...}
}
```

`dump()` writes one line; `dump_indented(2)` indents by two spaces, for people to read.
`set` and `push` return the value, so they chain, and make it an object or an array if it
was not one. A Rust value becomes a JSON one with `.into()`.

## JSON from the network

An `rdil_net::Response` parses its own body:

```rust
fn landed(s: &mut PageNative<'_>, r: &rdil_net::Response) {
    match r.json() {
        Err(err) => s.set_outcome(err.summary()),
        Ok(doc) => {
            s.set_title(doc["title"].to_str("").to_string());
            s.set_count(doc["items"].size() as i32);
        }
    }
}
```

## Into a list the screen shows

To show a JSON array in a `ListView`, copy each element into a struct the
screen declares, and hand the list to the screen. With

```dil
struct Book { title: string, year: int }

Shelf : Item {
    property list<Book> books: []
    ListView {
        id: list
        anchors.fill: parent
        model: books
        delegate: ItemDelegate { width: list.width; text: "{model.title} ({model.year})" }
    }
}
```

the Rust is a loop (`Book` is the struct rdilc wrote for `Book`, in the module of the `.dil`
that declares it):

```rust
let rows: Vec<Book> = doc["books"]
    .elements()
    .iter()
    .map(|b| Book { title: b["title"].to_str("").to_string(), year: b["year"].to_int(0) as i32 })
    .collect();
shelf.set_books(rows);
```

[Declared requests](09-declared-requests.md) can write this loop for you.

## Files people write: comments and trailing commas

Real JSON allows no comments and no comma after the last item. For a settings
file a person edits, relax both:

```rust
fn load_config(text: &str) -> Result<rdil_json::Value, rdil_json::Error> {
    let relaxed = rdil_json::Options { comments: true, trailing_commas: true, ..Default::default() };
    rdil_json::parse_with(text.as_bytes(), relaxed)
}
```

## Going further

- [JSON reference](../REFERENCE.md#json) — numbers, the streaming
  parser, what it costs
- `samples/fetch` — JSON from a real API into a list

## Next

[9. Declared requests](09-declared-requests.md)
