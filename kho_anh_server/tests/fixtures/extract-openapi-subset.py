"""Builds the vendored OpenAPI subset used by kho_anh_server's contract tests.

Usage: python3 -I extract_schemas.py <immich-openapi-specs.json> <tag> <commit> <out.json>
"""
import json
import sys

ROUTES = """
GET /server/ping
GET /server/version
GET /server/version-history
GET /server/features
GET /server/config
GET /server/media-types
GET /server/about
GET /server/storage
GET /server/statistics
GET /server/version-check
GET /server/license
POST /auth/login
POST /auth/logout
POST /auth/validateToken
GET /auth/status
POST /auth/change-password
POST /auth/session/lock
GET /users
GET /users/me
GET /users/me/preferences
PATCH /users/me/preferences
PATCH /users/me
GET /passkeys
GET /public/config
GET /users/me/onboarding
GET /users/me/license
GET /users/{id}
GET /users/{id}/profile-image
GET /sessions
DELETE /sessions/{id}
GET /api-keys
POST /api-keys
GET /api-keys/me
DELETE /api-keys/{id}
POST /assets
DELETE /assets
GET /assets/statistics
POST /assets/bulk-upload-check
PUT /assets/metadata
GET /assets/{id}
GET /assets/{id}/metadata
PUT /assets/{id}/metadata
GET /assets/{id}/thumbnail
GET /assets/{id}/original
GET /assets/{id}/video/playback
GET /albums
POST /albums
GET /albums/statistics
GET /albums/{id}
PUT /albums/{id}/assets
POST /sync/stream
GET /sync/ack
POST /sync/ack
DELETE /sync/ack
GET /timeline/buckets
GET /timeline/bucket
GET /memories
GET /partners
GET /shared-links
GET /stacks
POST /stacks
GET /tags
GET /notifications
GET /activities
GET /duplicates
GET /faces
GET /libraries
GET /map/markers
GET /people
GET /people/{id}/thumbnail
GET /search/explore
GET /search/cities
GET /search/suggestions
GET /search/person
GET /search/places
POST /search/metadata
POST /search/smart
POST /search/random
POST /search/large-assets
GET /view/folder
GET /view/folder/unique-paths
POST /trash/empty
POST /trash/restore
POST /trash/restore/assets
""".split("\n")

# Shapes that travel outside declared JSON responses: sync stream lines and the websocket event.
EXTRA = [
    "SyncAssetV2", "SyncAssetExifV1", "SyncAuthUserV1", "SyncAuthUserV2", "SyncUserV1", "SyncAlbumV2", "SyncAlbumV3",
    "SyncAlbumUserV1", "SyncAlbumToAssetV1", "SyncAssetMetadataV1", "SyncAssetDeleteV1", "SyncCompleteV1",
    "SyncEntityType", "SyncRequestType", "SyncStreamDto", "SyncAckSetDto", "SyncAckDeleteDto",
    "AssetBulkUploadCheckDto", "LoginCredentialDto", "AssetMetadataBulkUpsertDto", "CreateAlbumDto", "BulkIdsDto",
    "StackCreateDto", "AssetMediaCreateDto",
]
DROP = ("description", "example", "examples", "deprecated")


def clean(node):
    if isinstance(node, dict):
        return {k: clean(v) for k, v in node.items() if k not in DROP and not k.startswith("x-")}
    if isinstance(node, list):
        return [clean(v) for v in node]
    return node


def refs(node, found):
    if isinstance(node, dict):
        for key, value in node.items():
            if key == "$ref" and isinstance(value, str):
                found.add(value.rsplit("/", 1)[1])
            else:
                refs(value, found)
    elif isinstance(node, list):
        for value in node:
            refs(value, found)


def main():
    spec_path, tag, commit, out_path = sys.argv[1:5]
    spec = json.load(open(spec_path))
    schemas = spec["components"]["schemas"]
    responses, wanted, missing = {}, set(EXTRA), []
    for line in filter(None, (line.strip() for line in ROUTES)):
        method, path = line.split(" ")
        operation = spec["paths"].get(path, {}).get(method.lower())
        if operation is None:
            missing.append(line)
            continue
        entry = {}
        for status, response in operation["responses"].items():
            content = response.get("content", {})
            schema = content.get("application/json", {}).get("schema")
            entry[status] = clean(schema) if schema is not None else None
            refs(schema, wanted)
        request = operation.get("requestBody", {}).get("content", {})
        for body in request.values():
            refs(body.get("schema"), wanted)
        responses[line] = entry
    closure, queue = {}, sorted(wanted)
    while queue:
        name = queue.pop()
        if name in closure:
            continue
        if name not in schemas:
            missing.append("schema " + name)
            continue
        closure[name] = clean(schemas[name])
        more = set()
        refs(schemas[name], more)
        queue.extend(more - closure.keys())
    out = {
        "attribution": (
            "Subset of open-api/immich-openapi-specs.json from https://github.com/immich-app/immich "
            f"({tag}, commit {commit}), Copyright the Immich contributors, licensed AGPL-3.0. Reduced to the "
            "response declarations and schemas that kho_anh_server's contract tests check; descriptions and "
            "examples removed. Used as test data only, not compiled into the crate."
        ),
        "tag": tag,
        "commit": commit,
        "responses": responses,
        "schemas": dict(sorted(closure.items())),
    }
    with open(out_path, "w") as handle:
        json.dump(out, handle, indent=1, sort_keys=False)
        handle.write("\n")
    print(f"{len(responses)} routes, {len(closure)} schemas, missing: {missing}")


main()
