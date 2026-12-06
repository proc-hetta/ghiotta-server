use aide::OperationOutput;
use aide::generate::GenContext;
use aide::openapi::{
    Header, HeaderStyle, Operation, ParameterSchemaOrContent, ReferenceOr, Response as ResponseDoc,
    SchemaObject,
};
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use indexmap::IndexMap;

pub struct Created<T: IntoResponse = ()> {
    location: String,
    inner: T,
}

impl Created {
    #[must_use]
    pub fn new(location: impl AsRef<str>) -> Self {
        Self {
            location: String::from(location.as_ref()),
            inner: (),
        }
    }
}

impl<T: IntoResponse> Created<T> {
    #[must_use]
    pub fn body<U: IntoResponse>(self, body: U) -> Created<U> {
        Created::<U> {
            location: self.location,
            inner: body,
        }
    }
}

impl<T: IntoResponse> IntoResponse for Created<T> {
    fn into_response(self) -> Response {
        (
            StatusCode::CREATED,
            [(http::header::LOCATION, self.location)],
            self.inner,
        )
            .into_response()
    }
}

impl<T: IntoResponse + OperationOutput> OperationOutput for Created<T> {
    type Inner = T::Inner;

    fn operation_response(ctx: &mut GenContext, operation: &mut Operation) -> Option<ResponseDoc> {
        // Start from the body's documentation (e.g. the JSON schema of `Json<U>`),
        // then describe the 201 and its `Location` header.
        let mut response = T::operation_response(ctx, operation).unwrap_or_default();
        response.description = String::from("The requested entity has been created");
        response.headers.insert(
            String::from("Location"),
            ReferenceOr::Item(Header {
                description: Some(String::from("URL of the created entity")),
                style: HeaderStyle::Simple,
                required: true,
                deprecated: None,
                format: ParameterSchemaOrContent::Schema(SchemaObject {
                    json_schema: ctx.schema.subschema_for::<String>(),
                    example: None,
                    external_docs: None,
                }),
                example: None,
                examples: IndexMap::default(),
                extensions: IndexMap::default(),
            }),
        );
        Some(response)
    }

    fn inferred_responses(
        ctx: &mut GenContext,
        operation: &mut Operation,
    ) -> Vec<(Option<u16>, ResponseDoc)> {
        Self::operation_response(ctx, operation)
            .map(|response| (Some(201), response))
            .into_iter()
            .collect()
    }
}
