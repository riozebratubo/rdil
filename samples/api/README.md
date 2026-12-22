# Api

The `.req` sample: requests declared in a file, sent from a screen, with no C++
in between. It lists [JSONPlaceholder](https://jsonplaceholder.typicode.com)'s
users, shows a user's posts when one is tapped, and posts a new one as that
user.

```powershell
.\build.ps1 samples\api                # -> out\api.apk
.\build.ps1 samples\api -Install
.\tools\preview.ps1 -App samples\api        # the same screen on the desktop, fetching for real
```

| file | what it is |
|---|---|
| `api.req` | the three requests: `users`, `posts` and `newpost`, sharing a `Common` block |
| `api.dil` | the screen: three `Request` elements, two `ListView`s and a form |
| `api_types.h` | `app::User`, `app::Post` and the two models the arrays are merged into |
| `main.cpp` | `app.run<ui::Api>()`, and nothing else |

## What to look at

- **The arrays go straight into models.** `users` is
  `result json array path "" into model "app::users()" key "id"`: each element
  of the answer's top-level array becomes an `app::User`, member by member, and
  is merged into the model by `id`. A refresh that brings back the same users
  changes no row, so the list does not move. The screen's ListView is bound to
  the same model (`property model<User> users bind "app::user_rows()"`), and
  `User` is a `native struct` over `app::User`, so the screen reads the objects
  the mapping wrote.
- **Fields are typed and checked.** `userId: app.pickedId` on the `posts`
  element is the generated setter of a `param get int`. A misspelled field or a
  string there is an error when `api.dil` is compiled.
- **A bound field holds when it is sent.** `openUser()` writes `pickedId` and
  calls `postsReq.send()` on the next line. The request carries the new id,
  because `send()` evaluates the element's bound fields again before it goes.
- **The answer is read in DIL.** `newpost` maps its answer into a struct dilc
  writes (`type "Created"`), and the handler reads `result.id` and
  `result.title`. `result.count` is how many rows an `into model` request
  wrote.
- **Nothing to wire up.** `busy`, `status`, `failure`, `message` and `attempt`
  are read in bindings; there are no handlers for the spinner or the footer.

`gen/api.req.http` and `gen/api.req.curl.sh` in the build directory are the
same three requests as something you can fire by hand.

In the preview, the panel's **requests** section lists all three, lets you fill
their fields and send them, and logs every request the screen itself makes.
