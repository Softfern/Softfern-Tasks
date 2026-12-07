# Softfern Tasks API

The API server (`crates/api`) stores tasks for signed-in users so that desktop
clients can synchronize. Interactive documentation is served by the running
server:

- Swagger UI: `http://localhost:8080/docs`
- OpenAPI document: `http://localhost:8080/api-docs/openapi.json`

All endpoints except health checks and sign-in live under `/api/v1` and
exchange JSON. Timestamps are RFC 3339 in UTC, dates are `YYYY-MM-DD`, times
are `HH:MM:SS`, and ids are UUIDs.

## Authentication

Accounts use email and password. Passwords are hashed with Argon2id.

| Method | Path | Description |
| --- | --- | --- |
| POST | `/api/v1/auth/register` | Create an account. Returns tokens (201). |
| POST | `/api/v1/auth/login` | Sign in. Returns tokens. |
| POST | `/api/v1/auth/refresh` | Exchange a refresh token for new tokens. |
| POST | `/api/v1/auth/logout` | Revoke the current session, or all with `"all_sessions": true` (204). |
| GET | `/api/v1/auth/me` | The signed-in user. |
| PATCH | `/api/v1/auth/me` | Change display name or email. |
| POST | `/api/v1/auth/change-password` | Change the password; signs out every other session (204). |

A successful sign-in returns:

```json
{
  "access_token": "eyJ...",
  "token_type": "Bearer",
  "expires_in": 900,
  "refresh_token": "5f0c...",
  "refresh_expires_in": 2592000,
  "user": { "id": "...", "email": "ada@example.com", "display_name": "Ada", "created_at": "...", "updated_at": "..." }
}
```

Send the access token as `Authorization: Bearer <access_token>`.

- **Access tokens** are HS256 JWTs (issuer `softfern-tasks`, audience
  `softfern-tasks-api`) that expire after `ACCESS_TOKEN_TTL_SECONDS` (default
  15 minutes). Each one names its session. The server checks on every request
  that the session is still active, so signing out or changing the password
  takes effect immediately.
- **Refresh tokens** are random 256-bit values. The server stores only their
  SHA-256 hash. Each refresh token works once: `/auth/refresh` returns a new
  pair. If a token that was already used is presented again, the server
  assumes it was stolen and revokes the whole session.
- Register, login, refresh, and change-password are rate limited per client
  IP (`AUTH_RATE_LIMIT_PER_MINUTE`, default 20). When the limit is hit the
  server answers 429 with a `Retry-After` header.

## Resources

Every resource belongs to the signed-in user. The server answers 404 for
another user's resources, so it never reveals whether they exist.

### Projects

| Method | Path | Description |
| --- | --- | --- |
| GET | `/api/v1/projects` | All projects with `task_count` and `completed_task_count`. |
| POST | `/api/v1/projects` | Create (`name`, optional `description`, `color`, and client `id`). |
| GET | `/api/v1/projects/{id}` | One project. |
| PATCH | `/api/v1/projects/{id}` | Update any of `name`, `description`, `color`. |
| DELETE | `/api/v1/projects/{id}` | Delete. Its tasks stay and lose their project (204). |

`color` is `#RRGGBB`.

### Tasks

| Method | Path | Description |
| --- | --- | --- |
| GET | `/api/v1/tasks` | Filtered, sorted, paginated list. |
| POST | `/api/v1/tasks` | Create. |
| GET | `/api/v1/tasks/{id}` | One task with tags and subtasks. |
| PATCH | `/api/v1/tasks/{id}` | Partial update. |
| DELETE | `/api/v1/tasks/{id}` | Delete with its subtasks (204). |
| POST | `/api/v1/tasks/{id}/complete` | Mark completed. |
| POST | `/api/v1/tasks/{id}/restore` | Reopen a completed or cancelled task. |

Task fields: `title` (required, at most 200 characters), `description`,
`due_date`, `due_time` (needs a `due_date`), `priority` (`low`, `normal`,
`high`, `urgent`), `status` (`todo`, `in_progress`, `completed`, `cancelled`),
`project_id`, and `tag_ids` (at most 20). Responses add `tags`, `subtasks`,
`completed_at`, `created_at`, and `updated_at`.

In `PATCH`, an omitted field stays unchanged. `null` clears `due_date`,
`due_time`, and `project_id`. `tag_ids` replaces the whole tag set.

`GET /api/v1/tasks` accepts these query parameters:

| Parameter | Values |
| --- | --- |
| `search` | Text matched case-insensitively against title and description. |
| `status` | `open` (todo and in progress), `any` (default), or one status. |
| `priority` | One priority. |
| `project_id` | A project id, or `none`. |
| `tags` | Comma-separated tag ids. Matching tasks carry all of them. |
| `due` | `overdue`, `today`, `upcoming`, `none`, `any`. |
| `due_after`, `due_before` | Inclusive date bounds. |
| `today` | The client's local date, used by `due` (defaults to the UTC date). |
| `upcoming_days` | Look-ahead for `due=upcoming` (1 to 365, default 7). |
| `sort` | `created_at` (default), `updated_at`, `due_date`, `priority`, `title`. |
| `order` | `asc` or `desc`. Each sort field has a natural default. |
| `page`, `per_page` | Page from 1, size 1 to 200 (default 50). |

The response wraps the items:

```json
{ "items": [ ... ], "page": 1, "per_page": 50, "total": 120, "total_pages": 3 }
```

### Tags

| Method | Path | Description |
| --- | --- | --- |
| GET | `/api/v1/tags` | All tags. |
| POST | `/api/v1/tags` | Create. Names are unique per user, ignoring case (409 on duplicates). |
| PATCH | `/api/v1/tags/{id}` | Rename or recolour. |
| DELETE | `/api/v1/tags/{id}` | Delete and remove it from all tasks (204). |
| PUT | `/api/v1/tasks/{id}/tags/{tag_id}` | Add a tag to a task (204). |
| DELETE | `/api/v1/tasks/{id}/tags/{tag_id}` | Remove a tag from a task (204). |

### Subtasks

| Method | Path | Description |
| --- | --- | --- |
| GET | `/api/v1/tasks/{id}/subtasks` | Subtasks in order. |
| POST | `/api/v1/tasks/{id}/subtasks` | Add (`title`, optional `completed`, `position`, client `id`). |
| PATCH | `/api/v1/subtasks/{id}` | Update `title`, `completed`, or `position`. |
| POST | `/api/v1/subtasks/{id}/complete` | Mark done. |
| DELETE | `/api/v1/subtasks/{id}` | Delete (204). |

### Client-generated ids

Every create endpoint accepts an optional `id`. Offline clients create rows
with their own UUIDs and keep them when they synchronize later. If the id is
already taken, the server answers 409.

## Health

| Path | Description |
| --- | --- |
| `GET /health` | The process is running. |
| `GET /health/ready` | The database is reachable (503 otherwise). |

## Errors

Errors use the appropriate HTTP status and a consistent body:

```json
{
  "error": {
    "code": "validation_failed",
    "message": "the request contains invalid fields",
    "details": [{ "field": "title", "message": "must not be empty" }]
  }
}
```

| Status | `code` | When |
| --- | --- | --- |
| 400 | `bad_request` | Malformed JSON, query, or path. |
| 401 | `unauthorized` | Missing, expired, or revoked token; wrong credentials. Includes `WWW-Authenticate`. |
| 404 | `not_found` | No such resource, or not yours. |
| 408 | (empty body) | The request took longer than 30 seconds. |
| 409 | `conflict` | Duplicate email, tag name, or id. |
| 413 | `payload_too_large` | Body larger than 1 MiB. |
| 422 | `validation_failed` | Field-level validation errors in `details`. |
| 429 | `rate_limited` | Too many authentication requests. Includes `Retry-After`. |
| 500 | `internal_error` | Unexpected failure. Details are logged, never returned. |

## Example

```bash
API=http://localhost:8080/api/v1
TOKEN=$(curl -s -X POST $API/auth/register -H 'content-type: application/json' \
  -d '{"email":"ada@example.com","password":"correct horse battery"}' | jq -r .access_token)
curl -s -X POST $API/tasks -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{"title":"Write report","priority":"high","due_date":"2026-03-14"}'
curl -s "$API/tasks?status=open&sort=due_date" -H "authorization: Bearer $TOKEN"
```

## Configuration

The server reads its configuration from environment variables. See
[`.env.example`](../.env.example) for every variable with its default. The
server refuses to start without `DATABASE_URL` and a `JWT_SECRET` of at least
32 bytes. Configuration is logged at startup with the secrets redacted.
Request logs contain the method, path, status, latency, and request id, but
never headers or bodies.
