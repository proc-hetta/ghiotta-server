use aide::OperationOutput;
use aide::generate::GenContext;
use aide::openapi::{
    MediaType, Operation, ReferenceOr, Response as ResponseDoc, SchemaObject, SecurityScheme,
};
use aide::transform::TransformOperation;
use axum::Json;
use http::StatusCode;
use indexmap::IndexMap;
use schemars::JsonSchema;

use crate::errors::ApiError;
use crate::models::device_event::DeviceEvent;

// The OpenAPI security scheme of the tokens.
pub const BEARER_AUTH: &str = "bearerAuth";

pub(crate) fn bearer_scheme() -> SecurityScheme {
    SecurityScheme::Http {
        scheme: String::from("bearer"),
        bearer_format: Some(String::from("UUID")),
        description: Some(String::from("An authorized device's token")),
        extensions: IndexMap::default(),
    }
}

// The body of every error response (RFC 9457), for the API documentation;
// `problem_details` writes it.
#[derive(JsonSchema)]
#[expect(dead_code, reason = "only describes a body")]
struct Problem {
    /// `about:blank` when the status says it all.
    r#type: Option<String>,
    title: Option<String>,
    status: Option<u16>,
    detail: Option<String>,
}

pub(crate) fn problem_response(ctx: &mut GenContext, status: Option<StatusCode>) -> ResponseDoc {
    let description = match status.map(|status| status.as_u16()) {
        None => "Any other error",
        Some(400) => "Malformed request",
        Some(401) => "Missing, unknown or disabled token",
        Some(403) => "Needs an admin token",
        Some(404) => "Not found",
        Some(409) => "The name or token is already in use",
        Some(422) => "Invalid request, or not something the device can do",
        Some(502) => "matterjs-server, the device or the database failed",
        Some(503) => "Not connected to matterjs-server, or the device is offline or busy",
        Some(504) => "The device or matterjs-server didn't answer in time",
        Some(_) => status
            .and_then(|status| status.canonical_reason())
            .unwrap_or("Error"),
    };
    let media = MediaType {
        schema: Some(SchemaObject {
            json_schema: ctx.schema.subschema_for::<Problem>(),
            example: None,
            external_docs: None,
        }),
        ..MediaType::default()
    };
    ResponseDoc {
        description: String::from(description),
        content: IndexMap::from([(String::from("application/problem+json"), media)]),
        ..ResponseDoc::default()
    }
}

// Error statuses routes document, by what the route does; `problems` takes
// several.
// A path id: malformed, or unknown.
pub(crate) const BY_ID: &[StatusCode] = &[StatusCode::BAD_REQUEST, StatusCode::NOT_FOUND];
// A JSON body: malformed, or invalid.
pub(crate) const BODY: &[StatusCode] = &[StatusCode::BAD_REQUEST, StatusCode::UNPROCESSABLE_ENTITY];
// A name or token another entry has.
pub(crate) const TAKEN: &[StatusCode] = &[StatusCode::CONFLICT];
// A request refused after parsing, e.g. one that would leave no admin.
pub(crate) const REFUSED: &[StatusCode] = &[StatusCode::UNPROCESSABLE_ENTITY];
// Commissioning: no device answered with the code.
pub(crate) const NOT_DISCOVERED: &[StatusCode] = &[StatusCode::NOT_FOUND];
// A call to matterjs-server or the device.
pub(crate) const MATTER: &[StatusCode] = &[
    StatusCode::BAD_GATEWAY,
    StatusCode::SERVICE_UNAVAILABLE,
    StatusCode::GATEWAY_TIMEOUT,
];
// The device hub has stopped.
pub(crate) const HUB_STOPPED: &[StatusCode] = &[StatusCode::SERVICE_UNAVAILABLE];

// Documents the errors an operation answers with, beyond the ones every
// operation (or its token) has.
pub(crate) fn problems<'a>(
    mut op: TransformOperation<'a>,
    groups: &[&[StatusCode]],
) -> TransformOperation<'a> {
    let responses = op.inner_mut().responses.get_or_insert_default();
    aide::generate::in_context(|ctx| {
        for &status in groups.iter().copied().flatten() {
            responses.responses.insert(
                aide::openapi::StatusCode::Code(status.as_u16()),
                ReferenceOr::Item(problem_response(ctx, Some(status))),
            );
        }
    });
    op
}

impl OperationOutput for ApiError {
    type Inner = Self;

    fn operation_response(ctx: &mut GenContext, _: &mut Operation) -> Option<ResponseDoc> {
        Some(problem_response(ctx, None))
    }

    // The `default` response.
    fn inferred_responses(
        ctx: &mut GenContext,
        operation: &mut Operation,
    ) -> Vec<(Option<u16>, ResponseDoc)> {
        Self::operation_response(ctx, operation)
            .map(|response| (None, response))
            .into_iter()
            .collect()
    }
}

// aide can't describe `Sse`: document the 200 as a `text/event-stream` of
// `DeviceEvent`s, reusing the JSON schema aide generates for it.
pub(crate) fn document_event_stream(op: TransformOperation<'_>) -> TransformOperation<'_> {
    op.response_with::<200, Json<DeviceEvent>, _>(|mut response| {
        let content = &mut response.inner().content;
        if let Some(media) = content.shift_remove("application/json") {
            content.insert(String::from("text/event-stream"), media);
        }
        response.description(
            "Server-sent events: `snapshot`, then `device`, `removed`, `connection`, `preset` \
             and `preset_removed`. The event name says which `DeviceEvent` the data is; `id` \
             is its `seq`.",
        )
    })
}

// Its 404 isn't about a path id, as elsewhere.
pub(crate) fn document_commission(op: TransformOperation<'_>) -> TransformOperation<'_> {
    let mut op = problems(op, &[BODY, NOT_DISCOVERED, MATTER]);
    let not_found = op.inner_mut().responses.as_mut().and_then(|responses| {
        responses
            .responses
            .get_mut(&aide::openapi::StatusCode::Code(404))
    });
    if let Some(ReferenceOr::Item(response)) = not_found {
        response.description = String::from("No device answered with this code");
    }
    op
}
