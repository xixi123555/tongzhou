//! 账号与设备服务（gRPC）：邮箱注册/登录、扫码登录、设备绑定、9 位设备码刷新、
//! 6 位临时访问码（单次有效、10 分钟过期）、15 秒心跳在线状态与设备令牌校验。
//!
//! P1 使用进程内存储（见 docs/adr/0003-identity-in-memory-store.md），存储接口与协议
//! 已按后续替换 Postgres/Redis 的方式收拢在 [`IdentityStore`]。

use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rand::{Rng, RngCore};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tonic::{Request, Response, Status};
use tz_types::tz::identity::v1::identity_service_server::IdentityService as IdentityServiceApi;
use tz_types::tz::identity::v1::{
    AccessCodeInfo, AccountProfile, AuthSession, BindDeviceRequest, BindDeviceResponse,
    ConfirmQrLoginRequest, ConfirmQrLoginResponse, CreateQrLoginRequest, CreateQrLoginResponse,
    DeviceHeartbeatRequest, DeviceHeartbeatResponse, DeviceInfo, DeviceStatus, GetDeviceStatusRequest,
    GetDeviceStatusResponse, IssueAccessCodeRequest, IssueAccessCodeResponse, ListDevicesRequest,
    ListDevicesResponse, LoginRequest, LoginResponse, PollQrLoginRequest, PollQrLoginResponse, QrLoginState,
    QrLoginStatus, QrLoginTicket, RefreshDeviceCodeRequest, RefreshDeviceCodeResponse, RegisterRequest,
    RegisterResponse, VerifyAccessCodeRequest, VerifyAccessCodeResponse, VerifyDeviceTokenRequest,
    VerifyDeviceTokenResponse,
};

/// 服务名，用于日志、指标与 trace 资源属性。
pub const SERVICE_NAME: &str = "identity";

/// 临时访问码有效期：10 分钟。
pub const ACCESS_CODE_TTL_MS: i64 = 10 * 60 * 1000;
/// 账号访问令牌有效期：30 天。
pub const ACCESS_TOKEN_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// 被控端心跳周期 15 秒，超过 3 个周期视为离线。
pub const ONLINE_TTL_MS: i64 = 45 * 1000;
/// 扫码登录票据有效期：5 分钟。
pub const QR_TTL_MS: i64 = 5 * 60 * 1000;

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut buffer);
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn random_digits(len: usize, allow_leading_zero: bool) -> String {
    let mut rng = rand::thread_rng();
    let mut out = String::with_capacity(len);
    for index in 0..len {
        let digit =
            if index == 0 && !allow_leading_zero { rng.gen_range(1..=9) } else { rng.gen_range(0..=9) };
        out.push(char::from(b'0' + digit as u8));
    }
    out
}

/// 领域错误；gRPC 层映射为不同的 Status。
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("请求参数无效: {0}")]
    InvalidArgument(String),
    #[error("账号或密码不正确")]
    Unauthenticated,
    #[error("资源不存在: {0}")]
    NotFound(String),
    #[error("没有权限访问该设备")]
    PermissionDenied,
    #[error("冲突: {0}")]
    AlreadyExists(String),
}

impl From<StoreError> for Status {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::InvalidArgument(message) => Status::invalid_argument(message),
            StoreError::Unauthenticated => Status::unauthenticated("认证失败"),
            StoreError::NotFound(message) => Status::not_found(message),
            StoreError::PermissionDenied => Status::permission_denied("没有权限"),
            StoreError::AlreadyExists(message) => Status::already_exists(message),
        }
    }
}

#[derive(Clone)]
struct AccountRecord {
    profile: AccountProfile,
    password_hash: String,
}

#[derive(Clone)]
struct TokenRecord {
    account_id: String,
    expires_ts_ms: i64,
}

#[derive(Clone)]
struct DeviceRecord {
    device_id: String,
    account_id: String,
    name: String,
    host_public_key: String,
    device_token: String,
    created_ts_ms: i64,
    last_seen_ts_ms: Option<i64>,
}

impl DeviceRecord {
    fn to_info(&self, now_ms: i64) -> DeviceInfo {
        DeviceInfo {
            device_id: self.device_id.clone(),
            name: self.name.clone(),
            account_id: self.account_id.clone(),
            online: is_online(self.last_seen_ts_ms, now_ms),
            last_seen_ts_ms: self.last_seen_ts_ms.unwrap_or(0),
            created_ts_ms: self.created_ts_ms,
            host_public_key: self.host_public_key.clone(),
        }
    }
}

fn is_online(last_seen_ts_ms: Option<i64>, now_ms: i64) -> bool {
    last_seen_ts_ms.is_some_and(|seen| now_ms.saturating_sub(seen) <= ONLINE_TTL_MS)
}

struct AccessCodeRecord {
    code: String,
    expires_ts_ms: i64,
    used: bool,
}

enum QrState {
    Pending,
    Confirmed { account_id: String },
    Consumed,
}

struct QrRecord {
    expires_ts_ms: i64,
    state: QrState,
}

/// 进程内账号与设备存储。所有方法都显式传入 `now_ms`，便于测试过期逻辑。
#[derive(Default)]
pub struct IdentityStore {
    accounts: HashMap<String, AccountRecord>,
    account_ids: HashMap<String, String>,
    tokens: HashMap<String, TokenRecord>,
    devices: HashMap<String, DeviceRecord>,
    device_tokens: HashMap<String, String>,
    access_codes: HashMap<String, AccessCodeRecord>,
    qr_logins: HashMap<String, QrRecord>,
}

impl IdentityStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn issue_session(&mut self, account_id: &str, now_ms: i64) -> AuthSession {
        let token = random_hex(32);
        let expires_ts_ms = now_ms + ACCESS_TOKEN_TTL_MS;
        self.tokens.insert(token.clone(), TokenRecord { account_id: account_id.to_owned(), expires_ts_ms });
        let profile =
            self.accounts.get(account_id).map(|account| account.profile.clone()).unwrap_or_default();
        AuthSession { account: Some(profile), access_token: token, expires_ts_ms }
    }

    fn authenticate(&self, access_token: &str, now_ms: i64) -> Result<String, StoreError> {
        let record = self.tokens.get(access_token).ok_or(StoreError::Unauthenticated)?;
        if now_ms > record.expires_ts_ms {
            return Err(StoreError::Unauthenticated);
        }
        Ok(record.account_id.clone())
    }

    fn owned_device(&self, account_id: &str, device_id: &str) -> Result<&DeviceRecord, StoreError> {
        let device = self.devices.get(device_id).ok_or_else(|| StoreError::NotFound("设备不存在".into()))?;
        if device.account_id != account_id {
            return Err(StoreError::PermissionDenied);
        }
        Ok(device)
    }

    /// 注册邮箱/手机号账号并返回登录会话。
    pub fn register(&mut self, request: &RegisterRequest, now_ms: i64) -> Result<AuthSession, StoreError> {
        let email = request.email.trim().to_ascii_lowercase();
        let phone = request.phone.trim().to_owned();
        if email.is_empty() && phone.is_empty() {
            return Err(StoreError::InvalidArgument("需要邮箱或手机号".into()));
        }
        if !email.is_empty() && (!email.contains('@') || !email.contains('.')) {
            return Err(StoreError::InvalidArgument("邮箱格式不正确".into()));
        }
        if !phone.is_empty() && !(phone.chars().all(|c| c.is_ascii_digit()) && phone.len() >= 6) {
            return Err(StoreError::InvalidArgument("手机号格式不正确".into()));
        }
        let password = request.password.as_bytes();
        if password.len() < 8 {
            return Err(StoreError::InvalidArgument("密码至少 8 位".into()));
        }
        let identifier = if !email.is_empty() { email.clone() } else { phone.clone() };
        if self.account_ids.contains_key(&identifier) {
            return Err(StoreError::AlreadyExists("该邮箱或手机号已注册".into()));
        }
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(password, &salt)
            .map_err(|error| StoreError::InvalidArgument(format!("密码哈希失败: {error}")))?
            .to_string();
        let account_id = random_hex(8);
        let display_name = if request.display_name.trim().is_empty() {
            identifier.split('@').next().unwrap_or("用户").to_owned()
        } else {
            request.display_name.trim().to_owned()
        };
        let profile = AccountProfile {
            account_id: account_id.clone(),
            email: email.clone(),
            phone: phone.clone(),
            display_name,
        };
        self.accounts.insert(account_id.clone(), AccountRecord { profile, password_hash: hash });
        self.account_ids.insert(identifier, account_id.clone());
        if !email.is_empty() {
            self.account_ids.insert(email, account_id.clone());
        }
        if !phone.is_empty() {
            self.account_ids.insert(phone, account_id.clone());
        }
        Ok(self.issue_session(&account_id, now_ms))
    }

    /// 邮箱或手机号 + 密码登录。
    pub fn login(&mut self, request: &LoginRequest, now_ms: i64) -> Result<AuthSession, StoreError> {
        let identifier = request.identifier.trim().to_ascii_lowercase();
        let account_id = self.account_ids.get(&identifier).cloned().ok_or(StoreError::Unauthenticated)?;
        let account = self.accounts.get(&account_id).ok_or(StoreError::Unauthenticated)?;
        let parsed = PasswordHash::new(&account.password_hash).map_err(|_| StoreError::Unauthenticated)?;
        Argon2::default()
            .verify_password(request.password.as_bytes(), &parsed)
            .map_err(|_| StoreError::Unauthenticated)?;
        Ok(self.issue_session(&account_id, now_ms))
    }

    pub fn create_qr_login(&mut self, now_ms: i64) -> QrLoginTicket {
        let ticket = random_hex(16);
        self.qr_logins
            .insert(ticket.clone(), QrRecord { expires_ts_ms: now_ms + QR_TTL_MS, state: QrState::Pending });
        QrLoginTicket {
            qr_payload: format!("tz://login?ticket={ticket}"),
            ticket,
            expires_ts_ms: now_ms + QR_TTL_MS,
        }
    }

    pub fn confirm_qr_login(
        &mut self,
        ticket: &str,
        access_token: &str,
        now_ms: i64,
    ) -> Result<bool, StoreError> {
        let account_id = self.authenticate(access_token, now_ms)?;
        let record =
            self.qr_logins.get_mut(ticket).ok_or_else(|| StoreError::NotFound("票据不存在".into()))?;
        if now_ms > record.expires_ts_ms {
            return Ok(false);
        }
        if !matches!(record.state, QrState::Pending) {
            return Ok(false);
        }
        record.state = QrState::Confirmed { account_id };
        Ok(true)
    }

    pub fn poll_qr_login(
        &mut self,
        ticket: &str,
        now_ms: i64,
    ) -> Option<(QrLoginState, Option<AuthSession>)> {
        let (expired, confirmed) = {
            let record = self.qr_logins.get(ticket)?;
            let expired = now_ms > record.expires_ts_ms;
            let confirmed = match &record.state {
                QrState::Confirmed { account_id } => Some(account_id.clone()),
                _ => None,
            };
            (expired, confirmed)
        };
        if expired {
            return Some((QrLoginState::Expired, None));
        }
        if let Some(account_id) = confirmed {
            let session = self.issue_session(&account_id, now_ms);
            if let Some(record) = self.qr_logins.get_mut(ticket) {
                record.state = QrState::Consumed;
            }
            return Some((QrLoginState::Confirmed, Some(session)));
        }
        let state = match self.qr_logins.get(ticket)?.state {
            QrState::Pending => QrLoginState::Pending,
            QrState::Consumed => QrLoginState::Consumed,
            QrState::Confirmed { .. } => QrLoginState::Confirmed,
        };
        Some((state, None))
    }

    pub fn bind_device(
        &mut self,
        request: &BindDeviceRequest,
        now_ms: i64,
    ) -> Result<(DeviceInfo, String), StoreError> {
        let account_id = self.authenticate(&request.access_token, now_ms)?;
        if !request.host_public_key.is_empty() && request.host_public_key.len() > 4096 {
            return Err(StoreError::InvalidArgument("设备公钥过长".into()));
        }
        let device_id = loop {
            let candidate = random_digits(9, false);
            if !self.devices.contains_key(&candidate) {
                break candidate;
            }
        };
        let device_token = random_hex(32);
        let record = DeviceRecord {
            device_id: device_id.clone(),
            account_id,
            name: if request.name.trim().is_empty() {
                "remoteFuture 主机".to_owned()
            } else {
                request.name.trim().to_owned()
            },
            host_public_key: request.host_public_key.clone(),
            device_token: device_token.clone(),
            created_ts_ms: now_ms,
            last_seen_ts_ms: None,
        };
        self.device_tokens.insert(device_token.clone(), device_id.clone());
        self.devices.insert(device_id, record.clone());
        Ok((record.to_info(now_ms), device_token))
    }

    pub fn list_devices(&self, access_token: &str, now_ms: i64) -> Result<Vec<DeviceInfo>, StoreError> {
        let account_id = self.authenticate(access_token, now_ms)?;
        let mut devices: Vec<DeviceInfo> = self
            .devices
            .values()
            .filter(|device| device.account_id == account_id)
            .map(|device| device.to_info(now_ms))
            .collect();
        devices.sort_by_key(|device| device.created_ts_ms);
        Ok(devices)
    }

    /// 刷新设备码：旧设备码立即失效，设备令牌保持不变。
    pub fn refresh_device_code(
        &mut self,
        access_token: &str,
        device_id: &str,
        now_ms: i64,
    ) -> Result<DeviceInfo, StoreError> {
        let account_id = self.authenticate(access_token, now_ms)?;
        let old_device_id = self.owned_device(&account_id, device_id)?.device_id.clone();
        let new_device_id = loop {
            let candidate = random_digits(9, false);
            if !self.devices.contains_key(&candidate) {
                break candidate;
            }
        };
        let Some(mut record) = self.devices.remove(&old_device_id) else {
            return Err(StoreError::NotFound("设备不存在".into()));
        };
        record.device_id = new_device_id.clone();
        self.device_tokens.insert(record.device_token.clone(), new_device_id.clone());
        self.access_codes.remove(&old_device_id);
        let info = record.to_info(now_ms);
        self.devices.insert(new_device_id, record);
        Ok(info)
    }

    pub fn issue_access_code(
        &mut self,
        access_token: &str,
        device_id: &str,
        now_ms: i64,
    ) -> Result<AccessCodeInfo, StoreError> {
        let account_id = self.authenticate(access_token, now_ms)?;
        self.owned_device(&account_id, device_id)?;
        let code = random_digits(6, true);
        let expires_ts_ms = now_ms + ACCESS_CODE_TTL_MS;
        self.access_codes.insert(
            device_id.to_owned(),
            AccessCodeRecord { code: code.clone(), expires_ts_ms, used: false },
        );
        Ok(AccessCodeInfo { code, expires_ts_ms, device_id: device_id.to_owned() })
    }

    /// 校验临时访问码；有效即消费（单次有效）。
    pub fn verify_access_code(&mut self, device_id: &str, code: &str, now_ms: i64) -> (bool, String) {
        let Some(record) = self.access_codes.get_mut(device_id) else {
            return (false, "not_issued".into());
        };
        if record.used {
            return (false, "used".into());
        }
        if now_ms > record.expires_ts_ms {
            return (false, "expired".into());
        }
        if record.code != code {
            return (false, "invalid".into());
        }
        record.used = true;
        (true, String::new())
    }

    pub fn heartbeat(&mut self, device_id: &str, device_token: &str, now_ms: i64) -> Result<(), StoreError> {
        let token_device = self.device_tokens.get(device_token).ok_or(StoreError::Unauthenticated)?;
        if token_device != device_id {
            return Err(StoreError::Unauthenticated);
        }
        let device =
            self.devices.get_mut(device_id).ok_or_else(|| StoreError::NotFound("设备不存在".into()))?;
        if device.device_token != device_token {
            return Err(StoreError::Unauthenticated);
        }
        device.last_seen_ts_ms = Some(now_ms);
        Ok(())
    }

    pub fn device_status(&self, device_ids: &[String], now_ms: i64) -> Vec<DeviceStatus> {
        device_ids
            .iter()
            .map(|device_id| {
                let device = self.devices.get(device_id);
                DeviceStatus {
                    device_id: device_id.clone(),
                    online: device.is_some_and(|device| is_online(device.last_seen_ts_ms, now_ms)),
                    last_seen_ts_ms: device.and_then(|device| device.last_seen_ts_ms).unwrap_or(0),
                }
            })
            .collect()
    }

    pub fn verify_device_token(&self, device_id: &str, device_token: &str) -> (bool, String) {
        match self.devices.get(device_id) {
            Some(device) if device.device_token == device_token => (true, device.account_id.clone()),
            _ => (false, String::new()),
        }
    }
}

/// gRPC 身份服务实现。
#[derive(Clone)]
pub struct IdentityService {
    store: Arc<Mutex<IdentityStore>>,
}

impl Default for IdentityService {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityService {
    pub fn new() -> Self {
        Self { store: Arc::new(Mutex::new(IdentityStore::new())) }
    }

    pub fn with_store(store: IdentityStore) -> Self {
        Self { store: Arc::new(Mutex::new(store)) }
    }

    fn lock_store(&self) -> std::sync::MutexGuard<'_, IdentityStore> {
        self.store.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[tonic::async_trait]
impl IdentityServiceApi for IdentityService {
    async fn register(
        &self,
        request: Request<RegisterRequest>,
    ) -> Result<Response<RegisterResponse>, Status> {
        let session = self.lock_store().register(&request.into_inner(), now_ms())?;
        Ok(Response::new(RegisterResponse { session: Some(session) }))
    }

    async fn login(&self, request: Request<LoginRequest>) -> Result<Response<LoginResponse>, Status> {
        let session = self.lock_store().login(&request.into_inner(), now_ms())?;
        Ok(Response::new(LoginResponse { session: Some(session) }))
    }

    async fn create_qr_login(
        &self,
        _request: Request<CreateQrLoginRequest>,
    ) -> Result<Response<CreateQrLoginResponse>, Status> {
        let ticket = self.lock_store().create_qr_login(now_ms());
        Ok(Response::new(CreateQrLoginResponse { ticket: Some(ticket) }))
    }

    async fn poll_qr_login(
        &self,
        request: Request<PollQrLoginRequest>,
    ) -> Result<Response<PollQrLoginResponse>, Status> {
        let ticket = request.into_inner().ticket;
        let (state, session) = self
            .lock_store()
            .poll_qr_login(&ticket, now_ms())
            .ok_or_else(|| Status::not_found("票据不存在"))?;
        Ok(Response::new(PollQrLoginResponse {
            status: Some(QrLoginStatus { state: state as i32, session }),
        }))
    }

    async fn confirm_qr_login(
        &self,
        request: Request<ConfirmQrLoginRequest>,
    ) -> Result<Response<ConfirmQrLoginResponse>, Status> {
        let request = request.into_inner();
        let confirmed =
            self.lock_store().confirm_qr_login(&request.ticket, &request.access_token, now_ms())?;
        Ok(Response::new(ConfirmQrLoginResponse { confirmed }))
    }

    async fn bind_device(
        &self,
        request: Request<BindDeviceRequest>,
    ) -> Result<Response<BindDeviceResponse>, Status> {
        let (device, device_token) = self.lock_store().bind_device(&request.into_inner(), now_ms())?;
        Ok(Response::new(BindDeviceResponse { device: Some(device), device_token }))
    }

    async fn list_devices(
        &self,
        request: Request<ListDevicesRequest>,
    ) -> Result<Response<ListDevicesResponse>, Status> {
        let devices = self.lock_store().list_devices(&request.into_inner().access_token, now_ms())?;
        Ok(Response::new(ListDevicesResponse { devices }))
    }

    async fn refresh_device_code(
        &self,
        request: Request<RefreshDeviceCodeRequest>,
    ) -> Result<Response<RefreshDeviceCodeResponse>, Status> {
        let request = request.into_inner();
        let device =
            self.lock_store().refresh_device_code(&request.access_token, &request.device_id, now_ms())?;
        Ok(Response::new(RefreshDeviceCodeResponse { device: Some(device) }))
    }

    async fn issue_access_code(
        &self,
        request: Request<IssueAccessCodeRequest>,
    ) -> Result<Response<IssueAccessCodeResponse>, Status> {
        let request = request.into_inner();
        let code =
            self.lock_store().issue_access_code(&request.access_token, &request.device_id, now_ms())?;
        Ok(Response::new(IssueAccessCodeResponse { code: Some(code) }))
    }

    async fn verify_access_code(
        &self,
        request: Request<VerifyAccessCodeRequest>,
    ) -> Result<Response<VerifyAccessCodeResponse>, Status> {
        let request = request.into_inner();
        let (valid, reason) =
            self.lock_store().verify_access_code(&request.device_id, &request.code, now_ms());
        Ok(Response::new(VerifyAccessCodeResponse { valid, reason }))
    }

    async fn device_heartbeat(
        &self,
        request: Request<DeviceHeartbeatRequest>,
    ) -> Result<Response<DeviceHeartbeatResponse>, Status> {
        let request = request.into_inner();
        self.lock_store().heartbeat(&request.device_id, &request.device_token, now_ms())?;
        Ok(Response::new(DeviceHeartbeatResponse { server_ts_ms: now_ms() }))
    }

    async fn get_device_status(
        &self,
        request: Request<GetDeviceStatusRequest>,
    ) -> Result<Response<GetDeviceStatusResponse>, Status> {
        let statuses = self.lock_store().device_status(&request.into_inner().device_ids, now_ms());
        Ok(Response::new(GetDeviceStatusResponse { statuses }))
    }

    async fn verify_device_token(
        &self,
        request: Request<VerifyDeviceTokenRequest>,
    ) -> Result<Response<VerifyDeviceTokenResponse>, Status> {
        let request = request.into_inner();
        let (valid, account_id) =
            self.lock_store().verify_device_token(&request.device_id, &request.device_token);
        Ok(Response::new(VerifyDeviceTokenResponse { valid, account_id }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn register(store: &mut IdentityStore, email: &str) -> AuthSession {
        store
            .register(
                &RegisterRequest {
                    email: email.into(),
                    phone: String::new(),
                    password: "password123".into(),
                    display_name: "测试用户".into(),
                },
                1_000,
            )
            .expect("注册失败")
    }

    fn bind(store: &mut IdentityStore, token: &str) -> (DeviceInfo, String) {
        store
            .bind_device(
                &BindDeviceRequest {
                    access_token: token.into(),
                    name: "测试主机".into(),
                    host_public_key: "pk".into(),
                },
                1_000,
            )
            .expect("绑定失败")
    }

    #[test]
    fn register_login_and_password_validation() {
        let mut store = IdentityStore::new();
        let session = register(&mut store, "a@example.com");
        let account = session.account.expect("缺少账号");
        assert_eq!(account.email, "a@example.com");
        assert!(store
            .register(
                &RegisterRequest {
                    email: "a@example.com".into(),
                    phone: String::new(),
                    password: "password123".into(),
                    display_name: String::new(),
                },
                1_000
            )
            .is_err());
        assert!(store
            .login(&LoginRequest { identifier: "a@example.com".into(), password: "wrong".into() }, 1_000)
            .is_err());
        let logged_in = store
            .login(
                &LoginRequest { identifier: "a@example.com".into(), password: "password123".into() },
                1_000,
            )
            .expect("登录失败");
        assert_eq!(logged_in.account.expect("缺少账号").account_id, account.account_id);
    }

    #[test]
    fn device_access_code_is_single_use_and_expires() {
        let mut store = IdentityStore::new();
        let session = register(&mut store, "b@example.com");
        let token = session.access_token;
        let (device, _) = bind(&mut store, &token);
        assert_eq!(device.device_id.len(), 9);
        let code = store.issue_access_code(&token, &device.device_id, 5_000).expect("签发失败");
        assert_eq!(code.code.len(), 6);
        assert_eq!(code.expires_ts_ms, 5_000 + ACCESS_CODE_TTL_MS);
        assert_eq!(store.verify_access_code(&device.device_id, &code.code, 6_000), (true, String::new()));
        assert_eq!(store.verify_access_code(&device.device_id, &code.code, 6_000), (false, "used".into()));
        let second = store.issue_access_code(&token, &device.device_id, 7_000).expect("签发失败");
        assert_eq!(
            store.verify_access_code(&device.device_id, &second.code, 7_000 + ACCESS_CODE_TTL_MS + 1),
            (false, "expired".into())
        );
        assert_eq!(store.verify_access_code(&device.device_id, "000000", 7_000), (false, "invalid".into()));
    }

    #[test]
    fn heartbeat_online_window_and_refresh_code() {
        let mut store = IdentityStore::new();
        let session = register(&mut store, "c@example.com");
        let token = session.access_token;
        let (device, device_token) = bind(&mut store, &token);
        assert!(!store.device_status(std::slice::from_ref(&device.device_id), 10_000)[0].online);
        store.heartbeat(&device.device_id, &device_token, 10_000).expect("心跳失败");
        assert!(
            store.device_status(std::slice::from_ref(&device.device_id), 10_000 + ONLINE_TTL_MS)[0].online
        );
        assert!(
            !store.device_status(std::slice::from_ref(&device.device_id), 10_000 + ONLINE_TTL_MS + 1)[0]
                .online
        );
        assert!(store.heartbeat(&device.device_id, "bad-token", 10_000).is_err());
        assert_eq!(
            store.verify_device_token(&device.device_id, &device_token),
            (true, device.account_id.clone())
        );
        let refreshed = store.refresh_device_code(&token, &device.device_id, 11_000).expect("刷新失败");
        assert_ne!(refreshed.device_id, device.device_id);
        assert_eq!(refreshed.device_id.len(), 9);
        assert_eq!(store.verify_device_token(&device.device_id, &device_token), (false, String::new()));
        assert!(store.verify_device_token(&refreshed.device_id, &device_token).0);
        assert!(store.refresh_device_code("bad-token", &refreshed.device_id, 11_000).is_err());
    }

    #[test]
    fn qr_login_pending_confirm_and_consume() {
        let mut store = IdentityStore::new();
        let session = register(&mut store, "d@example.com");
        let ticket = store.create_qr_login(1_000);
        assert_eq!(store.poll_qr_login(&ticket.ticket, 1_000).expect("轮询失败").0, QrLoginState::Pending);
        assert!(store.confirm_qr_login(&ticket.ticket, &session.access_token, 1_000).expect("确认失败"));
        let (state, qr_session) = store.poll_qr_login(&ticket.ticket, 1_000).expect("轮询失败");
        assert_eq!(state, QrLoginState::Confirmed);
        assert!(qr_session.is_some());
        assert_eq!(store.poll_qr_login(&ticket.ticket, 1_000).expect("轮询失败").0, QrLoginState::Consumed);
        let expired = store.create_qr_login(1_000);
        assert_eq!(
            store.poll_qr_login(&expired.ticket, 1_000 + QR_TTL_MS + 1).expect("轮询失败").0,
            QrLoginState::Expired
        );
    }

    #[test]
    fn list_devices_only_returns_owner_devices() {
        let mut store = IdentityStore::new();
        let first = register(&mut store, "e@example.com");
        let second = register(&mut store, "f@example.com");
        bind(&mut store, &first.access_token);
        bind(&mut store, &second.access_token);
        bind(&mut store, &first.access_token);
        let devices = store.list_devices(&first.access_token, 1_000).expect("查询失败");
        assert_eq!(devices.len(), 2);
        assert!(devices.iter().all(|device| !device.account_id.is_empty()));
        assert!(store.list_devices("bad-token", 1_000).is_err());
        // 访问码/刷新不能跨账号操作。
        let other_device =
            store.list_devices(&second.access_token, 1_000).expect("查询失败")[0].device_id.clone();
        assert!(store.issue_access_code(&first.access_token, &other_device, 1_000).is_err());
    }
}
