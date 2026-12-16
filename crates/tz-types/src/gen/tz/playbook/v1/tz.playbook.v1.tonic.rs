// @generated
/// Generated client implementations.
pub mod playbook_service_client {
    #![allow(
        unused_variables,
        dead_code,
        missing_docs,
        clippy::wildcard_imports,
        clippy::let_unit_value,
        clippy::double_must_use,
    )]
    use tonic::codegen::*;
    use tonic::codegen::http::Uri;
    /** Playbook 增删改查、发布/停用与症状检索。
*/
    #[derive(Debug, Clone)]
    pub struct PlaybookServiceClient<T> {
        inner: tonic::client::Grpc<T>,
    }
    impl PlaybookServiceClient<tonic::transport::Channel> {
        /// Attempt to create a new client by connecting to a given endpoint.
        pub async fn connect<D>(dst: D) -> Result<Self, tonic::transport::Error>
        where
            D: TryInto<tonic::transport::Endpoint>,
            D::Error: Into<StdError>,
        {
            let conn = tonic::transport::Endpoint::new(dst)?.connect().await?;
            Ok(Self::new(conn))
        }
    }
    impl<T> PlaybookServiceClient<T>
    where
        T: tonic::client::GrpcService<tonic::body::Body>,
        T::Error: Into<StdError>,
        T::ResponseBody: Body<Data = Bytes> + std::marker::Send + 'static,
        <T::ResponseBody as Body>::Error: Into<StdError> + std::marker::Send,
    {
        pub fn new(inner: T) -> Self {
            let inner = tonic::client::Grpc::new(inner);
            Self { inner }
        }
        pub fn with_origin(inner: T, origin: Uri) -> Self {
            let inner = tonic::client::Grpc::with_origin(inner, origin);
            Self { inner }
        }
        pub fn with_interceptor<F>(
            inner: T,
            interceptor: F,
        ) -> PlaybookServiceClient<InterceptedService<T, F>>
        where
            F: tonic::service::Interceptor,
            T::ResponseBody: Default,
            T: tonic::codegen::Service<
                http::Request<tonic::body::Body>,
                Response = http::Response<
                    <T as tonic::client::GrpcService<tonic::body::Body>>::ResponseBody,
                >,
            >,
            <T as tonic::codegen::Service<
                http::Request<tonic::body::Body>,
            >>::Error: Into<StdError> + std::marker::Send + std::marker::Sync,
        {
            PlaybookServiceClient::new(InterceptedService::new(inner, interceptor))
        }
        /// Compress requests with the given encoding.
        ///
        /// This requires the server to support it otherwise it might respond with an
        /// error.
        #[must_use]
        pub fn send_compressed(mut self, encoding: CompressionEncoding) -> Self {
            self.inner = self.inner.send_compressed(encoding);
            self
        }
        /// Enable decompressing responses.
        #[must_use]
        pub fn accept_compressed(mut self, encoding: CompressionEncoding) -> Self {
            self.inner = self.inner.accept_compressed(encoding);
            self
        }
        /// Limits the maximum size of a decoded message.
        ///
        /// Default: `4MB`
        #[must_use]
        pub fn max_decoding_message_size(mut self, limit: usize) -> Self {
            self.inner = self.inner.max_decoding_message_size(limit);
            self
        }
        /// Limits the maximum size of an encoded message.
        ///
        /// Default: `usize::MAX`
        #[must_use]
        pub fn max_encoding_message_size(mut self, limit: usize) -> Self {
            self.inner = self.inner.max_encoding_message_size(limit);
            self
        }
        ///
        pub async fn create_playbook(
            &mut self,
            request: impl tonic::IntoRequest<super::CreatePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::CreatePlaybookResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/CreatePlaybook",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "CreatePlaybook"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn get_playbook(
            &mut self,
            request: impl tonic::IntoRequest<super::GetPlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::GetPlaybookResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/GetPlaybook",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "GetPlaybook"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn list_playbooks(
            &mut self,
            request: impl tonic::IntoRequest<super::ListPlaybooksRequest>,
        ) -> std::result::Result<
            tonic::Response<super::ListPlaybooksResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/ListPlaybooks",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "ListPlaybooks"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn update_playbook(
            &mut self,
            request: impl tonic::IntoRequest<super::UpdatePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::UpdatePlaybookResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/UpdatePlaybook",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "UpdatePlaybook"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn delete_playbook(
            &mut self,
            request: impl tonic::IntoRequest<super::DeletePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::DeletePlaybookResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/DeletePlaybook",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "DeletePlaybook"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn publish_playbook(
            &mut self,
            request: impl tonic::IntoRequest<super::PublishPlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::PublishPlaybookResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/PublishPlaybook",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "PublishPlaybook"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn disable_playbook(
            &mut self,
            request: impl tonic::IntoRequest<super::DisablePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::DisablePlaybookResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/DisablePlaybook",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "DisablePlaybook"),
                );
            self.inner.unary(req, path, codec).await
        }
        ///
        pub async fn search_playbooks(
            &mut self,
            request: impl tonic::IntoRequest<super::SearchPlaybooksRequest>,
        ) -> std::result::Result<
            tonic::Response<super::SearchPlaybooksResponse>,
            tonic::Status,
        > {
            self.inner
                .ready()
                .await
                .map_err(|e| {
                    tonic::Status::unknown(
                        format!("Service was not ready: {}", e.into()),
                    )
                })?;
            let codec = tonic_prost::ProstCodec::default();
            let path = http::uri::PathAndQuery::from_static(
                "/tz.playbook.v1.PlaybookService/SearchPlaybooks",
            );
            let mut req = request.into_request();
            req.extensions_mut()
                .insert(
                    GrpcMethod::new("tz.playbook.v1.PlaybookService", "SearchPlaybooks"),
                );
            self.inner.unary(req, path, codec).await
        }
    }
}
/// Generated server implementations.
pub mod playbook_service_server {
    #![allow(
        unused_variables,
        dead_code,
        missing_docs,
        clippy::wildcard_imports,
        clippy::let_unit_value,
        clippy::double_must_use,
    )]
    use tonic::codegen::*;
    /// Generated trait containing gRPC methods that should be implemented for use with PlaybookServiceServer.
    #[async_trait]
    pub trait PlaybookService: std::marker::Send + std::marker::Sync + 'static {
        ///
        async fn create_playbook(
            &self,
            request: tonic::Request<super::CreatePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::CreatePlaybookResponse>,
            tonic::Status,
        >;
        ///
        async fn get_playbook(
            &self,
            request: tonic::Request<super::GetPlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::GetPlaybookResponse>,
            tonic::Status,
        >;
        ///
        async fn list_playbooks(
            &self,
            request: tonic::Request<super::ListPlaybooksRequest>,
        ) -> std::result::Result<
            tonic::Response<super::ListPlaybooksResponse>,
            tonic::Status,
        >;
        ///
        async fn update_playbook(
            &self,
            request: tonic::Request<super::UpdatePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::UpdatePlaybookResponse>,
            tonic::Status,
        >;
        ///
        async fn delete_playbook(
            &self,
            request: tonic::Request<super::DeletePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::DeletePlaybookResponse>,
            tonic::Status,
        >;
        ///
        async fn publish_playbook(
            &self,
            request: tonic::Request<super::PublishPlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::PublishPlaybookResponse>,
            tonic::Status,
        >;
        ///
        async fn disable_playbook(
            &self,
            request: tonic::Request<super::DisablePlaybookRequest>,
        ) -> std::result::Result<
            tonic::Response<super::DisablePlaybookResponse>,
            tonic::Status,
        >;
        ///
        async fn search_playbooks(
            &self,
            request: tonic::Request<super::SearchPlaybooksRequest>,
        ) -> std::result::Result<
            tonic::Response<super::SearchPlaybooksResponse>,
            tonic::Status,
        >;
    }
    /** Playbook 增删改查、发布/停用与症状检索。
*/
    #[derive(Debug)]
    pub struct PlaybookServiceServer<T> {
        inner: Arc<T>,
        accept_compression_encodings: EnabledCompressionEncodings,
        send_compression_encodings: EnabledCompressionEncodings,
        max_decoding_message_size: Option<usize>,
        max_encoding_message_size: Option<usize>,
    }
    impl<T> PlaybookServiceServer<T> {
        pub fn new(inner: T) -> Self {
            Self::from_arc(Arc::new(inner))
        }
        pub fn from_arc(inner: Arc<T>) -> Self {
            Self {
                inner,
                accept_compression_encodings: Default::default(),
                send_compression_encodings: Default::default(),
                max_decoding_message_size: None,
                max_encoding_message_size: None,
            }
        }
        pub fn with_interceptor<F>(
            inner: T,
            interceptor: F,
        ) -> InterceptedService<Self, F>
        where
            F: tonic::service::Interceptor,
        {
            InterceptedService::new(Self::new(inner), interceptor)
        }
        /// Enable decompressing requests with the given encoding.
        #[must_use]
        pub fn accept_compressed(mut self, encoding: CompressionEncoding) -> Self {
            self.accept_compression_encodings.enable(encoding);
            self
        }
        /// Compress responses with the given encoding, if the client supports it.
        #[must_use]
        pub fn send_compressed(mut self, encoding: CompressionEncoding) -> Self {
            self.send_compression_encodings.enable(encoding);
            self
        }
        /// Limits the maximum size of a decoded message.
        ///
        /// Default: `4MB`
        #[must_use]
        pub fn max_decoding_message_size(mut self, limit: usize) -> Self {
            self.max_decoding_message_size = Some(limit);
            self
        }
        /// Limits the maximum size of an encoded message.
        ///
        /// Default: `usize::MAX`
        #[must_use]
        pub fn max_encoding_message_size(mut self, limit: usize) -> Self {
            self.max_encoding_message_size = Some(limit);
            self
        }
    }
    impl<T, B> tonic::codegen::Service<http::Request<B>> for PlaybookServiceServer<T>
    where
        T: PlaybookService,
        B: Body + std::marker::Send + 'static,
        B::Error: Into<StdError> + std::marker::Send + 'static,
    {
        type Response = http::Response<tonic::body::Body>;
        type Error = std::convert::Infallible;
        type Future = BoxFuture<Self::Response, Self::Error>;
        fn poll_ready(
            &mut self,
            _cx: &mut Context<'_>,
        ) -> Poll<std::result::Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
        fn call(&mut self, req: http::Request<B>) -> Self::Future {
            match req.uri().path() {
                "/tz.playbook.v1.PlaybookService/CreatePlaybook" => {
                    #[allow(non_camel_case_types)]
                    struct CreatePlaybookSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::CreatePlaybookRequest>
                    for CreatePlaybookSvc<T> {
                        type Response = super::CreatePlaybookResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::CreatePlaybookRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::create_playbook(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = CreatePlaybookSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/GetPlaybook" => {
                    #[allow(non_camel_case_types)]
                    struct GetPlaybookSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::GetPlaybookRequest>
                    for GetPlaybookSvc<T> {
                        type Response = super::GetPlaybookResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::GetPlaybookRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::get_playbook(&inner, request).await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = GetPlaybookSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/ListPlaybooks" => {
                    #[allow(non_camel_case_types)]
                    struct ListPlaybooksSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::ListPlaybooksRequest>
                    for ListPlaybooksSvc<T> {
                        type Response = super::ListPlaybooksResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::ListPlaybooksRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::list_playbooks(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = ListPlaybooksSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/UpdatePlaybook" => {
                    #[allow(non_camel_case_types)]
                    struct UpdatePlaybookSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::UpdatePlaybookRequest>
                    for UpdatePlaybookSvc<T> {
                        type Response = super::UpdatePlaybookResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::UpdatePlaybookRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::update_playbook(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = UpdatePlaybookSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/DeletePlaybook" => {
                    #[allow(non_camel_case_types)]
                    struct DeletePlaybookSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::DeletePlaybookRequest>
                    for DeletePlaybookSvc<T> {
                        type Response = super::DeletePlaybookResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::DeletePlaybookRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::delete_playbook(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = DeletePlaybookSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/PublishPlaybook" => {
                    #[allow(non_camel_case_types)]
                    struct PublishPlaybookSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::PublishPlaybookRequest>
                    for PublishPlaybookSvc<T> {
                        type Response = super::PublishPlaybookResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::PublishPlaybookRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::publish_playbook(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = PublishPlaybookSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/DisablePlaybook" => {
                    #[allow(non_camel_case_types)]
                    struct DisablePlaybookSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::DisablePlaybookRequest>
                    for DisablePlaybookSvc<T> {
                        type Response = super::DisablePlaybookResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::DisablePlaybookRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::disable_playbook(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = DisablePlaybookSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                "/tz.playbook.v1.PlaybookService/SearchPlaybooks" => {
                    #[allow(non_camel_case_types)]
                    struct SearchPlaybooksSvc<T: PlaybookService>(pub Arc<T>);
                    impl<
                        T: PlaybookService,
                    > tonic::server::UnaryService<super::SearchPlaybooksRequest>
                    for SearchPlaybooksSvc<T> {
                        type Response = super::SearchPlaybooksResponse;
                        type Future = BoxFuture<
                            tonic::Response<Self::Response>,
                            tonic::Status,
                        >;
                        fn call(
                            &mut self,
                            request: tonic::Request<super::SearchPlaybooksRequest>,
                        ) -> Self::Future {
                            let inner = Arc::clone(&self.0);
                            let fut = async move {
                                <T as PlaybookService>::search_playbooks(&inner, request)
                                    .await
                            };
                            Box::pin(fut)
                        }
                    }
                    let accept_compression_encodings = self.accept_compression_encodings;
                    let send_compression_encodings = self.send_compression_encodings;
                    let max_decoding_message_size = self.max_decoding_message_size;
                    let max_encoding_message_size = self.max_encoding_message_size;
                    let inner = self.inner.clone();
                    let fut = async move {
                        let method = SearchPlaybooksSvc(inner);
                        let codec = tonic_prost::ProstCodec::default();
                        let mut grpc = tonic::server::Grpc::new(codec)
                            .apply_compression_config(
                                accept_compression_encodings,
                                send_compression_encodings,
                            )
                            .apply_max_message_size_config(
                                max_decoding_message_size,
                                max_encoding_message_size,
                            );
                        let res = grpc.unary(method, req).await;
                        Ok(res)
                    };
                    Box::pin(fut)
                }
                _ => {
                    Box::pin(async move {
                        let mut response = http::Response::new(
                            tonic::body::Body::default(),
                        );
                        let headers = response.headers_mut();
                        headers
                            .insert(
                                tonic::Status::GRPC_STATUS,
                                (tonic::Code::Unimplemented as i32).into(),
                            );
                        headers
                            .insert(
                                http::header::CONTENT_TYPE,
                                tonic::metadata::GRPC_CONTENT_TYPE,
                            );
                        Ok(response)
                    })
                }
            }
        }
    }
    impl<T> Clone for PlaybookServiceServer<T> {
        fn clone(&self) -> Self {
            let inner = self.inner.clone();
            Self {
                inner,
                accept_compression_encodings: self.accept_compression_encodings,
                send_compression_encodings: self.send_compression_encodings,
                max_decoding_message_size: self.max_decoding_message_size,
                max_encoding_message_size: self.max_encoding_message_size,
            }
        }
    }
    /// Generated gRPC service name
    pub const SERVICE_NAME: &str = "tz.playbook.v1.PlaybookService";
    impl<T> tonic::server::NamedService for PlaybookServiceServer<T> {
        const NAME: &'static str = SERVICE_NAME;
    }
}
