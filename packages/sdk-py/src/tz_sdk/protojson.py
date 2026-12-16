"""betterproto 与规范 proto JSON 之间的枚举名转换。

betterproto 会剥掉枚举值前缀（例如 `OBSERVE_MODE_UI_TREE` 变成 `UI_TREE`），
而网关使用 protobuf 官方 JSON 映射（保留完整枚举值名）。本模块按生成类的
字段元数据递归转换，确保 Python SDK 与 TS/Rust 走同一份 proto JSON 契约。
"""

from __future__ import annotations

from enum import Enum
from typing import Any, get_origin

import betterproto

_MISSING = object()


def _screaming(name: str) -> str:
    chars: list[str] = []
    for index, char in enumerate(name):
        if char.isupper() and index > 0:
            chars.append("_")
        chars.append(char.upper())
    return "".join(chars)


def _is_enum(value: Any) -> bool:
    return isinstance(value, type) and (issubclass(value, Enum) or issubclass(value, betterproto.Enum))


def _enum_prefix(enum_cls: type[Any]) -> str:
    # betterproto 仅在枚举值带完整前缀时剥离前缀；此时零值成员名为 UNSPECIFIED。
    if any(member.name == "UNSPECIFIED" for member in enum_cls):
        return f"{_screaming(enum_cls.__name__)}_"
    return ""


def _convert_enum(enum_cls: type[Any], value: Any, to_canonical: bool) -> Any:
    prefix = _enum_prefix(enum_cls)
    if not prefix or not isinstance(value, str):
        return value
    if to_canonical:
        return value if value.startswith(prefix) else f"{prefix}{value}"
    return value[len(prefix) :] if value.startswith(prefix) else value


def _snake(name: str) -> str:
    return "".join(f"_{char.lower()}" if char.isupper() else char for char in name)


def _field_class(message_cls: type[betterproto.Message], json_name: str) -> tuple[Any, Any]:
    metadata: Any = message_cls._betterproto  # type: ignore[arg-type]
    snake = _snake(json_name)
    field_name = snake if snake in metadata.cls_by_field else f"{snake}_"
    return metadata.cls_by_field.get(field_name, _MISSING), field_name


def _is_repeated(message_cls: type[betterproto.Message], field_name: str) -> bool:
    annotation = getattr(message_cls, "__annotations__", {}).get(field_name)
    return get_origin(annotation) is list


def _convert_message(message_cls: type[betterproto.Message], payload: Any, to_canonical: bool) -> Any:
    if isinstance(payload, list):
        return [_convert_message(message_cls, item, to_canonical) for item in payload]
    if not isinstance(payload, dict):
        return payload
    result: dict[str, Any] = {}
    for key, value in payload.items():
        field_cls, field_name = _field_class(message_cls, key)
        if field_cls is _MISSING:
            result[key] = value
            continue
        repeated = _is_repeated(message_cls, field_name)
        values = value if repeated and isinstance(value, list) else [value]
        converted: list[Any] = []
        for item in values:
            if _is_enum(field_cls):
                converted.append(_convert_enum(field_cls, item, to_canonical))
            elif isinstance(field_cls, type) and issubclass(field_cls, betterproto.Message):
                converted.append(_convert_message(field_cls, item, to_canonical))
            else:
                converted.append(item)
        result[key] = converted if repeated else converted[0]
    return result


def to_canonical(message_cls: type[betterproto.Message], payload: Any) -> Any:
    """betterproto JSON -> 规范 proto JSON（枚举补全前缀）。"""
    return _convert_message(message_cls, payload, True)


def to_betterproto(message_cls: type[betterproto.Message], payload: Any) -> Any:
    """规范 proto JSON -> betterproto JSON（枚举去前缀）。"""
    return _convert_message(message_cls, payload, False)
