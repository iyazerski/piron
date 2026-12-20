#!/usr/bin/env bash
set -euo pipefail
umask 077

APP_ID="${MS_STORE_APP_ID:-9NR0NNKBHHTC}"
VERSION="${VERSION:?VERSION is required}"
MSIX_PATH="${MSIX_PATH:?MSIX_PATH is required}"

for var in AZURE_TENANT_ID AZURE_CLIENT_ID AZURE_CLIENT_SECRET; do
  if [ -z "${!var:-}" ]; then
    echo "::error::$var secret is required to submit to the Microsoft Store" >&2
    exit 1
  fi
done

if [ ! -f "$MSIX_PATH" ]; then
  echo "::error::MSIX package not found: $MSIX_PATH" >&2
  exit 1
fi

API_BASE="https://manage.devcenter.microsoft.com/v1.0/my/applications/${APP_ID}"
PKG_NAME="Piron-${VERSION}.msix"

work="$(mktemp -d)"
SUBMISSION_ID=""
COMMITTED=false
TOKEN=""

get_token() {
  local response
  response="$(curl -fsS -X POST \
    "https://login.microsoftonline.com/${AZURE_TENANT_ID}/oauth2/token" \
    --data-urlencode "grant_type=client_credentials" \
    --data-urlencode "client_id=${AZURE_CLIENT_ID}" \
    --data-urlencode "client_secret=${AZURE_CLIENT_SECRET}" \
    --data-urlencode "resource=https://manage.devcenter.microsoft.com")"
  TOKEN="$(jq -er '.access_token' <<< "$response")"
}

api() {
  local method="$1" url="$2"
  shift 2
  local body="$work/response.json" code
  code="$(curl -sS -o "$body" -w '%{http_code}' -X "$method" \
    -H "Authorization: Bearer ${TOKEN}" \
    -H "Content-Type: application/json" \
    "$url" "$@")"
  if [ "$code" -lt 200 ] || [ "$code" -ge 300 ]; then
    echo "::error::${method} ${url} returned HTTP ${code}" >&2
    cat "$body" >&2
    echo >&2
    return 1
  fi
  cat "$body"
}

cleanup() {
  if [ "$COMMITTED" = false ] && [ -n "$SUBMISSION_ID" ] && [ -n "$TOKEN" ]; then
    echo "Deleting uncommitted draft submission ${SUBMISSION_ID}..." >&2
    api DELETE "${API_BASE}/submissions/${SUBMISSION_ID}" > /dev/null 2>&1 || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT

get_token

echo "Checking app ${APP_ID} in Partner Center..."
app="$(api GET "$API_BASE")"
pending_id="$(jq -r '.pendingApplicationSubmission.id // empty' <<< "$app")"
if [ -n "$pending_id" ]; then
  echo "::error::Submission ${pending_id} is already in progress in Partner Center; finish or delete it first." >&2
  exit 1
fi
published_id="$(jq -r '.lastPublishedApplicationSubmission.id // empty' <<< "$app")"
if [ -z "$published_id" ]; then
  echo "::error::App ${APP_ID} has no published submission yet; complete the first submission in Partner Center." >&2
  exit 1
fi

echo "Creating submission..."
api POST "${API_BASE}/submissions" -H "Content-Length: 0" > "$work/submission.json"
SUBMISSION_ID="$(jq -er '.id' "$work/submission.json")"
FILE_UPLOAD_URL="$(jq -er '.fileUploadUrl' "$work/submission.json")"

jq --arg pkg "$PKG_NAME" --arg notes "${RELEASE_NOTES:-}" '
  del(.fileUploadUrl)
  | .targetPublishMode = "Immediate"
  | .applicationPackages = (
      [(.applicationPackages // [])[] | . + {
        fileStatus: "PendingDelete",
        minimumDirectXVersion: (.minimumDirectXVersion // "None"),
        minimumSystemRam: (.minimumSystemRam // "None")
      }]
      + [{
        fileName: $pkg,
        fileStatus: "PendingUpload",
        minimumDirectXVersion: "None",
        minimumSystemRam: "None"
      }]
    )
  | if ($notes != "") and (.listings["en-us"].baseListing != null) then
      .listings["en-us"].baseListing.releaseNotes = $notes
    else
      .
    end
' "$work/submission.json" > "$work/update.json"

echo "Updating submission ${SUBMISSION_ID} with ${PKG_NAME}..."
api PUT "${API_BASE}/submissions/${SUBMISSION_ID}" --data-binary "@$work/update.json" > /dev/null

cp "$MSIX_PATH" "$work/$PKG_NAME"
zip -0 -q -j "$work/upload.zip" "$work/$PKG_NAME"

echo "Uploading ${PKG_NAME}..."
curl -fsS -X PUT -T "$work/upload.zip" \
  -H "x-ms-blob-type: BlockBlob" \
  -H "x-ms-version: 2023-11-03" \
  "$FILE_UPLOAD_URL" > /dev/null

# Refresh the token in case upload took a while.
get_token

echo "Committing submission ${SUBMISSION_ID}..."
api POST "${API_BASE}/submissions/${SUBMISSION_ID}/commit" \
  -d '{"status":"CommitStarted"}' > /dev/null
COMMITTED=true

for attempt in $(seq 1 40); do
  status_json="$(api GET "${API_BASE}/submissions/${SUBMISSION_ID}/status")"
  status="$(jq -er '.status' <<< "$status_json")"
  echo "Submission ${SUBMISSION_ID} status: ${status} (${attempt}/40)"
  case "$status" in
    CommitStarted)
      sleep 15
      ;;
    CommitFailed)
      jq '.statusDetails' <<< "$status_json" >&2
      echo "::error::Microsoft Store submission ${SUBMISSION_ID} failed to commit." >&2
      exit 1
      ;;
    PreProcessingFailed|CertificationFailed|ReleaseFailed|PublishFailed)
      jq '.statusDetails' <<< "$status_json" >&2
      echo "::error::Microsoft Store submission ${SUBMISSION_ID} failed: ${status}" >&2
      exit 1
      ;;
    *)
      echo "Submitted ${PKG_NAME} to Microsoft Store (submission ${SUBMISSION_ID}, status: ${status})."
      exit 0
      ;;
  esac
done

echo "::error::Timed out waiting for submission ${SUBMISSION_ID} to leave CommitStarted." >&2
exit 1
