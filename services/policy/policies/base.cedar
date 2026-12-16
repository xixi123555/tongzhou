// AI 与人控制端在授权范围内、风险不超过自动阈值且未过期时可直接执行。
permit (
  principal is TZ::Actor,
  action == TZ::Action::"act",
  resource is TZ::Target
)
when {
  (principal.type == "ai" || principal.type == "human_remote") &&
  (context.grant.allowed_apps.isEmpty() || context.grant.allowed_apps.contains(resource.app)) &&
  (resource.path == "" || context.grant.allowed_paths.contains(resource.path)) &&
  (resource.domain == "" || context.grant.allowed_domains.contains(resource.domain)) &&
  (context.grant.allowed_action_kinds.isEmpty() || context.grant.allowed_action_kinds.contains(context.action_kind)) &&
  context.now_ts_ms <= context.grant.expires_ts_ms &&
  context.risk <= context.grant.max_auto_risk
};

// 经过人工批准的动作：HIGH 需要批准，CRITICAL 还需要强认证；范围与有效期不可被批准绕过。
permit (
  principal is TZ::Actor,
  action == TZ::Action::"act",
  resource is TZ::Target
)
when {
  (principal.type == "ai" || principal.type == "human_remote") &&
  context.approval.granted == true &&
  (context.risk != 4 || context.approval.strong_auth == true) &&
  (context.grant.allowed_apps.isEmpty() || context.grant.allowed_apps.contains(resource.app)) &&
  (resource.path == "" || context.grant.allowed_paths.contains(resource.path)) &&
  (resource.domain == "" || context.grant.allowed_domains.contains(resource.domain)) &&
  (context.grant.allowed_action_kinds.isEmpty() || context.grant.allowed_action_kinds.contains(context.action_kind)) &&
  context.now_ts_ms <= context.grant.expires_ts_ms
};

// CRITICAL 未获得强认证时一律禁止（即使企业策略放宽也不可调低）。
forbid (
  principal,
  action,
  resource
)
when {
  context.risk == 4 &&
  !(context.approval.granted == true && context.approval.strong_auth == true)
};

// 授权过期后不可执行任何动作。
forbid (
  principal,
  action,
  resource
)
when {
  context.now_ts_ms > context.grant.expires_ts_ms
};
