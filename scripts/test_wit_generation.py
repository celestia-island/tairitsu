#!/usr/bin/env python3
"""
WIT Generation Test Suite

Tests for WebIDL parsing and WIT generation correctness.

Run with: pytest scripts/test_wit_generation.py -v
"""

from __future__ import annotations

import datetime
import shutil
import sys
import time
from contextlib import contextmanager
from datetime import timezone
from pathlib import Path

import pytest

# Add scripts directory to path
scripts_dir = Path(__file__).parent
sys.path.insert(0, str(scripts_dir))

import generate_browser_wit  # noqa: E402  (imports scripts/ via sys.path above)
from generate_browser_wit import (  # noqa: E402  (imports scripts/ via sys.path above)
    convert_type,
    camel_to_kebab,
    sanitize_wit_ident,
    parse_webidl_file,
    generate_domain_wit,
    _parse_params,
    _parse_member,
    TYPE_ALIASES,
    WIT_KEYWORDS,
    WIT_VERSION,
    WebIDLInterface,
    WebIDLMember,
)

# ------
# Fixtures
# ------


@pytest.fixture(autouse=True)
def reset_type_aliases() -> None:
    """Reset TYPE_ALIASES before each test."""
    TYPE_ALIASES.clear()


@pytest.fixture
def sample_webidl_simple() -> str:
    """Simple WebIDL interface for testing."""
    return """
    interface ExampleInterface {
        attribute DOMString name;
        readonly attribute long id;
        void doSomething();
        long calculate(in long a, in long b);
    };
    """


@pytest.fixture
def sample_webidl_with_inheritance() -> str:
    """WebIDL interface with inheritance."""
    return """
    interface BaseInterface {
        attribute DOMString baseProp;
    };

    interface DerivedInterface : BaseInterface {
        attribute DOMString derivedProp;
        void derivedMethod();
    };
    """


@pytest.fixture
def sample_webidl_partial() -> str:
    """WebIDL with partial interface."""
    return """
    interface MouseEvent {
        readonly attribute long screenX;
        readonly attribute long screenY;
    };

    partial interface MouseEvent {
        readonly attribute long clientX;
        readonly attribute long clientY;
    };
    """


@pytest.fixture
def sample_webidl_with_params() -> str:
    """WebIDL with complex parameter types."""
    return """
    interface ComplexInterface {
        void methodWithOptional(optional DOMString name = "");
        void methodWithVariadic(DOMString... values);
        void methodWithMixed(long required, optional boolean flag = false);
    };
    """


# ------
# Type Conversion Tests (convert_type function)
# ------


class TestTypeConversion:
    """Test WebIDL to WIT type conversions."""

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # Boolean types
            ("boolean", "bool"),
            # Integer types
            ("byte", "s8"),
            ("octet", "u8"),
            ("short", "s16"),
            ("unsigned short", "u16"),
            ("long", "s32"),
            ("unsigned long", "u32"),
            ("long long", "s64"),
            ("unsigned long long", "u64"),
            # Float types
            ("float", "f32"),
            ("unrestricted float", "f32"),
            ("double", "f64"),
            ("unrestricted double", "f64"),
            # String types
            ("DOMString", "string"),
            ("USVString", "string"),
            ("ByteString", "string"),
            ("CSSOMString", "string"),
            # Void/undefined
            ("void", "_"),
            ("undefined", "_"),
            # Special numeric types
            ("DOMHighResTimeStamp", "f64"),
            ("DOMTimeStamp", "u64"),
            # Buffer types
            ("ArrayBuffer", "list<u8>"),
            ("SharedArrayBuffer", "list<u8>"),
            ("DataView", "list<u8>"),
            ("Int8Array", "list<s8>"),
            ("Uint8Array", "list<u8>"),
            ("Uint16Array", "list<u16>"),
            ("Uint32Array", "list<u32>"),
            ("Float32Array", "list<f32>"),
            ("Float64Array", "list<f64>"),
            # String lists
            ("DOMStringList", "list<string>"),
            # Callback/handle types
            ("EventHandler", "u64"),
            ("Function", "u64"),
            ("MutationCallback", "u64"),
            # Generic types
            ("any", "string"),
            ("object", "u64"),
            ("symbol", "u64"),
            ("bigint", "u64"),
        ],
    )
    def test_basic_type_mapping(self, webidl_type: str, expected_wit: str) -> None:
        """Test basic WebIDL to WIT type mappings."""
        assert convert_type(webidl_type) == expected_wit

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # Nullable primitives
            ("boolean?", "option<bool>"),
            ("long?", "option<s32>"),
            ("unsigned long?", "option<u32>"),
            ("double?", "option<f64>"),
            ("DOMString?", "option<string>"),
            # Note: void? returns option<_> which is the actual behavior
            # but _ is a special marker for void return, not really a type
            ("void?", "_"),  # void is special, nullable void is still void
            # Nullable interface types
            ("Event?", "option<u64>"),
            ("Element?", "option<u64>"),
            ("Node?", "option<u64>"),
            # Nullable callback types
            ("EventHandler?", "option<u64>"),
        ],
    )
    def test_nullable_types(self, webidl_type: str, expected_wit: str) -> None:
        """Test nullable type conversion (T?)."""
        assert convert_type(webidl_type) == expected_wit

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # Boolean priority in unions
            ("(boolean or DOMString)", "bool"),
            ("(DOMString or boolean)", "bool"),
            ("(boolean or long)", "bool"),
            # String priority (when no boolean)
            ("(DOMString or USVString)", "string"),
            ("(USVString or ByteString)", "string"),
            ("(DOMString or long)", "string"),
            # Numeric priority
            ("(long or double)", "f64"),
            ("(short or unsigned long)", "f64"),
            # With undefined/null (should be ignored)
            ("(boolean or undefined)", "bool"),
            ("(DOMString or null)", "string"),
            # Nullable unions
            ("(boolean or DOMString)?", "option<bool>"),
            ("(DOMString or long)?", "option<string>"),
            # Complex unions
            ("(boolean or DOMString or long)", "bool"),
            ("(DOMString or long or double)", "string"),
        ],
    )
    def test_union_types(self, webidl_type: str, expected_wit: str) -> None:
        """Test union type conversion (T1 or T2)."""
        assert convert_type(webidl_type) == expected_wit

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # Basic sequences
            ("sequence<boolean>", "list<bool>"),
            ("sequence<long>", "list<s32>"),
            ("sequence<DOMString>", "list<string>"),
            ("sequence<Event>", "list<u64>"),
            # FrozenArray
            ("FrozenArray<long>", "list<s32>"),
            ("FrozenArray<DOMString>", "list<string>"),
            # ObservableArray
            ("ObservableArray<double>", "list<f64>"),
            # Nested sequences (simplified)
            ("sequence<sequence<long>>", "list<list<s32>>"),
            # Nullable sequences
            ("sequence<DOMString>?", "option<list<string>>"),
            ("sequence<long>?", "option<list<s32>>"),
        ],
    )
    def test_sequence_types(self, webidl_type: str, expected_wit: str) -> None:
        """Test sequence type conversion (sequence<T>)."""
        assert convert_type(webidl_type) == expected_wit

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # Basic Promise
            ("Promise<void>", "u64"),
            ("Promise<DOMString>", "u64"),
            ("Promise<Event>", "u64"),
            ("Promise<boolean>", "u64"),
            # Nullable Promise
            ("Promise<void>?", "option<u64>"),
            ("Promise<DOMString>?", "option<u64>"),
        ],
    )
    def test_promise_types(self, webidl_type: str, expected_wit: str) -> None:
        """Test Promise type conversion."""
        assert convert_type(webidl_type) == expected_wit

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # Basic record
            ("record<DOMString, DOMString>", "string"),
            ("record<USVString, long>", "string"),
            # Nullable record
            ("record<DOMString, DOMString>?", "option<string>"),
        ],
    )
    def test_record_types(self, webidl_type: str, expected_wit: str) -> None:
        """Test record type conversion."""
        assert convert_type(webidl_type) == expected_wit

    @pytest.mark.parametrize(
        "webidl_type,expected_wit",
        [
            # DOMRect special handling
            ("DOMRect", "dom-rect"),
            ("DOMRectReadOnly", "dom-rect"),
            ("DOMRectInit", "dom-rect"),
            ("TextRectangle", "dom-rect"),
            # Nullable DOMRect
            ("DOMRect?", "option<dom-rect>"),
            ("DOMRectReadOnly?", "option<dom-rect>"),
        ],
    )
    def test_special_record_types(self, webidl_type: str, expected_wit: str) -> None:
        """Test special record type overrides (DOMRect variants)."""
        assert convert_type(webidl_type) == expected_wit

    def test_interface_types_default_to_u64(self) -> None:
        """Test that unknown interface types default to u64 handles."""
        # Common browser interfaces
        for iface in ["Event", "Element", "Node", "Document", "Window"]:
            assert convert_type(iface) == "u64"
            assert convert_type(f"{iface}?") == "option<u64>"

    def test_extended_attribute_removal(self) -> None:
        """Test that extended attributes in [ ] are removed."""
        # Extended attributes should be stripped
        assert convert_type("[EnforceRange] long") == "s32"
        assert convert_type("[Clamp] unsigned long") == "u32"


# ------
# Identifier Conversion Tests
# ------


class TestCamelToKebab:
    """Test CamelCase to kebab-case conversion."""

    @pytest.mark.parametrize(
        "input_name,expected",
        [
            # Simple cases
            ("HTMLElement", "html-element"),
            ("XMLHttpRequest", "xml-http-request"),
            ("CSSStyleDeclaration", "css-style-declaration"),
            # camelCase
            ("addEventListener", "add-event-listener"),
            ("getElementById", "get-element-by-id"),
            ("innerHTML", "inner-html"),
            # Single word
            ("name", "name"),
            ("Name", "name"),
            # Numbers
            ("node123", "node123"),
            ("test123Value", "test123-value"),
            # Multiple consecutive caps
            ("XMLParser", "xml-parser"),
            ("IOStream", "io-stream"),
            # Underscores (should be replaced with hyphens)
            ("my_variable", "my-variable"),
            ("__private__", "private"),
            # Already kebab
            ("already-kebab", "already-kebab"),
            # Empty after cleaning
            ("", "unknown"),
            ("___", "unknown"),
        ],
    )
    def test_camel_to_kebab(self, input_name: str, expected: str) -> None:
        """Test camelCase to kebab-case conversion."""
        assert camel_to_kebab(input_name) == expected

    def test_leading_digit_handling(self) -> None:
        """Test that identifiers starting with digits get 'n-' prefix."""
        assert camel_to_kebab("123test") == "n-123test"
        assert camel_to_kebab("0abc") == "n-0abc"

    def test_multiple_consecutive_hyphens_collapsed(self) -> None:
        """Test that multiple consecutive hyphens are collapsed."""
        assert camel_to_kebab("test---case") == "test-case"
        assert camel_to_kebab("test___case") == "test-case"


class TestSanitizeWitIdent:
    """Test WIT identifier sanitization."""

    @pytest.mark.parametrize(
        "input_name,expected",
        [
            # Normal identifiers
            ("normal", "normal"),
            ("CamelCase", "camel-case"),
            ("already-kebab", "already-kebab"),
            # WIT keywords should be escaped
            ("use", "%use"),
            ("type", "%type"),
            ("func", "%func"),
            ("list", "%list"),
            ("string", "%string"),
            ("bool", "%bool"),
            ("u8", "%u8"),
            ("u64", "%u64"),
            ("from", "%from"),
            ("true", "%true"),
            # Non-alphanumeric characters removed
            # Note: spaces are also removed, not just replaced
            ("test@var", "testvar"),
            ("test#var", "testvar"),
            ("test$var", "testvar"),
            ("test var", "testvar"),
            # Multiple special chars
            ("test@#$var", "testvar"),
            # Empty after sanitization
            ("@#$", "unknown"),
            ("", "unknown"),
        ],
    )
    def test_sanitize_wit_ident(self, input_name: str, expected: str) -> None:
        """Test WIT identifier sanitization."""
        assert sanitize_wit_ident(input_name) == expected

    def test_all_wit_keywords_are_escaped(self) -> None:
        """Verify all WIT keywords are properly escaped."""
        for keyword in WIT_KEYWORDS:
            result = sanitize_wit_ident(keyword)
            assert result == f"%{keyword}", f"Keyword '{keyword}' should be escaped"


# ------
# WebIDL Parsing Tests
# ------


class TestWebIDLParsing:
    """Test WebIDL parsing functionality."""

    def test_parse_simple_interface(self, sample_webidl_simple: str) -> None:
        """Test parsing a simple interface."""
        interfaces = parse_webidl_file(sample_webidl_simple, "test")

        assert "ExampleInterface" in interfaces
        iface = interfaces["ExampleInterface"]
        assert iface.name == "ExampleInterface"
        assert iface.inheritance is None
        assert not iface.is_partial
        assert not iface.is_mixin

    def test_parse_interface_members(self, sample_webidl_simple: str) -> None:
        """Test parsing interface members (attributes and operations)."""
        interfaces = parse_webidl_file(sample_webidl_simple, "test")
        iface = interfaces["ExampleInterface"]

        # Should have attributes and operations
        assert len(iface.members) >= 4

        # Check for attribute members
        attrs = [m for m in iface.members if m.kind == "attribute"]
        assert len(attrs) >= 2

        # Check for operation members
        ops = [m for m in iface.members if m.kind == "operation"]
        assert len(ops) >= 2

    def test_parse_interface_inheritance(self, sample_webidl_with_inheritance: str) -> None:
        """Test parsing interface with inheritance."""
        interfaces = parse_webidl_file(sample_webidl_with_inheritance, "test")

        # Check base interface
        assert "BaseInterface" in interfaces
        base = interfaces["BaseInterface"]
        assert base.inheritance is None

        # Check derived interface
        assert "DerivedInterface" in interfaces
        derived = interfaces["DerivedInterface"]
        assert derived.inheritance == "BaseInterface"

    def test_parse_partial_interface(self, sample_webidl_partial: str) -> None:
        """Test parsing partial interfaces."""
        interfaces = parse_webidl_file(sample_webidl_partial, "test")

        assert "MouseEvent" in interfaces
        mouse_event = interfaces["MouseEvent"]

        # Should have members from both base and partial
        assert len(mouse_event.members) >= 4

        # Check for expected attributes
        attr_names = {m.name for m in mouse_event.members if m.kind == "attribute"}
        assert "screenX" in attr_names
        assert "screenY" in attr_names
        assert "clientX" in attr_names
        assert "clientY" in attr_names

    def test_parse_readonly_attribute(self) -> None:
        """Test parsing readonly attributes."""
        webidl = """
        interface Example {
            readonly attribute DOMString readOnlyProp;
            attribute DOMString writableProp;
        };
        """
        interfaces = parse_webidl_file(webidl, "test")
        iface = interfaces["Example"]

        readonly_attrs = [m for m in iface.members if m.kind == "attribute" and m.readonly]
        writable_attrs = [m for m in iface.members if m.kind == "attribute" and not m.readonly]

        assert len(readonly_attrs) == 1
        assert readonly_attrs[0].name == "readOnlyProp"

        assert len(writable_attrs) == 1
        assert writable_attrs[0].name == "writableProp"

    def test_parse_static_members(self) -> None:
        """Test parsing static members."""
        webidl = """
        interface Example {
            static DOMString staticMethod();
            static readonly attribute long staticProp;
        };
        """
        interfaces = parse_webidl_file(webidl, "test")
        iface = interfaces["Example"]

        static_members = [m for m in iface.members if m.static]
        assert len(static_members) >= 2

    def test_parse_mixin_interface(self) -> None:
        """Test parsing mixin interfaces."""
        webidl = """
        interface mixin ExampleMixin {
            void mixinMethod();
        };

        interface Example {
            void regularMethod();
        };
        """
        interfaces = parse_webidl_file(webidl, "test")

        assert "ExampleMixin" in interfaces
        mixin = interfaces["ExampleMixin"]
        assert mixin.is_mixin

        assert "Example" in interfaces
        regular = interfaces["Example"]
        assert not regular.is_mixin


class TestParameterParsing:
    """Test WebIDL parameter parsing."""

    def test_parse_simple_parameters(self) -> None:
        """Test parsing simple parameters."""
        params = _parse_params("in long a, in DOMString b, in boolean c")

        assert len(params) == 3
        assert params[0].name == "a"
        # Note: 'in' keyword is preserved in the idl_type
        assert params[0].idl_type == "in long"
        assert not params[0].optional

        assert params[1].name == "b"
        assert params[1].idl_type == "in DOMString"

        assert params[2].name == "c"
        assert params[2].idl_type == "in boolean"

    def test_parse_optional_parameters(self) -> None:
        """Test parsing optional parameters."""
        params = _parse_params("optional DOMString name, optional long value")

        assert len(params) == 2
        assert params[0].optional
        assert params[0].idl_type == "DOMString"

        assert params[1].optional
        assert params[1].idl_type == "long"

    def test_parse_variadic_parameters(self) -> None:
        """Test parsing variadic (rest) parameters."""
        params = _parse_params("DOMString... values")

        assert len(params) == 1
        assert params[0].variadic
        assert params[0].name == "values"
        assert params[0].idl_type == "DOMString"

    def test_parse_parameters_with_defaults(self) -> None:
        """Test parsing parameters with default values."""
        params = _parse_params('DOMString name = "", long count = 0')

        assert len(params) == 2
        # Default values should be stripped
        assert params[0].name == "name"
        assert params[0].idl_type == "DOMString"

        assert params[1].name == "count"
        assert params[1].idl_type == "long"

    def test_parse_complex_parameters(self) -> None:
        """Test parsing complex parameter types."""
        params = _parse_params("sequence<long> numbers, record<DOMString, long> map")

        assert len(params) == 2
        assert params[0].idl_type == "sequence<long>"
        assert params[1].idl_type == "record<DOMString, long>"

    def test_parse_empty_parameters(self) -> None:
        """Test parsing empty parameter list."""
        params = _parse_params("")
        assert len(params) == 0

        params = _parse_params("   ")
        assert len(params) == 0


class TestMemberParsing:
    """Test individual member parsing."""

    def test_parse_attribute_member(self) -> None:
        """Test parsing attribute members."""
        stmt = "readonly attribute DOMString href"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "attribute"
        assert member.name == "href"
        assert member.idl_type == "DOMString"
        assert member.readonly
        assert not member.static

    def test_parse_writable_attribute(self) -> None:
        """Test parsing writable (non-readonly) attributes."""
        stmt = "attribute DOMString title"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "attribute"
        assert member.name == "title"
        assert not member.readonly

    def test_parse_static_attribute(self) -> None:
        """Test parsing static attributes."""
        stmt = "static readonly attribute long length"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "attribute"
        assert member.static
        assert member.readonly

    def test_parse_operation_member(self) -> None:
        """Test parsing operation members."""
        stmt = "void stopPropagation()"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "operation"
        assert member.name == "stopPropagation"
        assert member.idl_type == "void"

    def test_parse_operation_with_return_type(self) -> None:
        """Test parsing operations with return types."""
        stmt = "DOMString getItem(in long index)"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "operation"
        assert member.name == "getItem"
        assert member.idl_type == "DOMString"
        assert len(member.params) == 1
        assert member.params[0].name == "index"

    def test_parse_static_operation(self) -> None:
        """Test parsing static operations."""
        stmt = "static DOMString create()"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "operation"
        assert member.static

    def test_parse_constructor_is_skipped(self) -> None:
        """Test that constructors are skipped."""
        stmt = "constructor()"
        member = _parse_member(stmt)

        assert member is None

    def test_parse_const_is_skipped(self) -> None:
        """Test that const members are skipped."""
        stmt = "const unsigned short NODE_TYPE = 1"
        member = _parse_member(stmt)

        assert member is None

    def test_parse_iterable_is_skipped(self) -> None:
        """Test that iterable declarations are skipped."""
        stmt = "iterable<long>"
        member = _parse_member(stmt)

        assert member is None

    def test_parse_stringifier_attribute(self) -> None:
        """Test parsing stringifier attributes."""
        stmt = "stringifier attribute USVString href"
        member = _parse_member(stmt)

        assert member is not None
        assert member.kind == "attribute"
        assert member.name == "href"


# ------
# Typedef Resolution Tests
# ------


class TestTypedefResolution:
    """Test typedef (type alias) resolution."""

    def test_typedef_resolution_in_convert_type(self) -> None:
        """Test that typedefs are resolved in convert_type."""
        TYPE_ALIASES["BinaryType"] = "DOMString"
        TYPE_ALIASES["CustomID"] = "unsigned long"

        assert convert_type("BinaryType") == "string"
        assert convert_type("CustomID") == "u32"

    def test_nullable_typedef(self) -> None:
        """Test nullable typedef types.

        Note: The current implementation does NOT resolve typedefs
        when they have a nullable suffix. The typedef lookup happens
        before nullable processing, so "MaybeString?" won't match
        "MaybeString" in TYPE_ALIASES.
        """
        TYPE_ALIASES["MaybeString"] = "DOMString"

        # Without nullable, it resolves correctly
        assert convert_type("MaybeString") == "string"

        # With nullable, it doesn't resolve (limitation of current impl)
        # This is expected behavior - unknown type defaults to u64
        assert convert_type("MaybeString?") == "option<u64>"

    def test_typedef_in_sequence(self) -> None:
        """Test typedef used in sequence."""
        TYPE_ALIASES["CustomString"] = "DOMString"

        assert convert_type("sequence<CustomString>") == "list<string>"

    def test_typedef_in_union(self) -> None:
        """Test typedef used in union types.

        Note: Similar to nullable typedefs, typedefs inside unions
        are not resolved because the union processing happens before
        typedef resolution can be applied to individual union members.
        """
        TYPE_ALIASES["CustomBool"] = "boolean"

        # The typedef inside a union is not resolved
        # Union falls back to string (first non-undefined/null type)
        assert convert_type("(CustomBool or DOMString)") == "string"

        # But the typedef alone resolves correctly
        assert convert_type("CustomBool") == "bool"

    def test_parse_typedef_from_webidl(self) -> None:
        """Test parsing typedef from WebIDL text."""
        webidl = """
        typedef DOMString BinaryType;
        typedef unsigned long CustomID;

        interface Example {
            BinaryType getType();
            CustomID getID();
        };
        """
        interfaces = parse_webidl_file(webidl, "test")  # noqa: F841  (registers types into globals the asserts below check)

        # Typedefs should be registered
        assert "BinaryType" in TYPE_ALIASES
        assert TYPE_ALIASES["BinaryType"] == "DOMString"
        assert "CustomID" in TYPE_ALIASES
        assert TYPE_ALIASES["CustomID"] == "unsigned long"

        # And convert_type should resolve them
        assert convert_type("BinaryType") == "string"
        assert convert_type("CustomID") == "u32"


# ------
# Integration Tests
# ------


class TestIntegration:
    """Integration tests for complete workflows."""

    def test_complete_parsing_and_conversion_workflow(self) -> None:
        """Test complete workflow from WebIDL to WIT types."""
        webidl = """
        typedef sequence<DOMString> StringList;

        interface Example {
            attribute DOMString name;
            readonly attribute long id;
            void doSomething(optional boolean flag = false);
            StringList getNames();
            long calculate(in long a, in long b);
        };
        """

        interfaces = parse_webidl_file(webidl, "test")
        assert "Example" in interfaces

        iface = interfaces["Example"]
        assert len(iface.members) >= 5

        # Verify type conversions work correctly
        for member in iface.members:
            if member.kind == "attribute":
                wit_type = convert_type(member.idl_type)
                assert wit_type in ("string", "s32", "_")
            elif member.kind == "operation":
                ret_type = convert_type(member.idl_type)
                assert ret_type in ("_", "string", "s32", "list<string>")

    def test_real_world_dom_interface(self) -> None:
        """Test parsing a realistic DOM interface."""
        webidl = """
        interface Event {
            readonly attribute DOMString type;
            readonly attribute EventTarget? target;
            readonly attribute boolean bubbles;
            void stopPropagation();
            void preventDefault();
        };

        interface EventTarget {
            void addEventListener(DOMString type, EventHandler callback);
            void removeEventListener(DOMString type, EventHandler callback);
        };
        """

        interfaces = parse_webidl_file(webidl, "test")

        # Check Event interface
        assert "Event" in interfaces
        event = interfaces["Event"]
        assert event.inheritance is None

        event_attrs = [m for m in event.members if m.kind == "attribute"]
        assert len(event_attrs) >= 3

        # Check EventTarget interface
        assert "EventTarget" in interfaces
        target = interfaces["EventTarget"]

        target_ops = [m for m in target.members if m.kind == "operation"]
        assert len(target_ops) >= 2


# ------
# Generated header: determinism
# ------


def _sample_interfaces() -> list[WebIDLInterface]:
    """Minimal corpus that renders a non-empty domain (one interface block)."""
    return [
        WebIDLInterface(
            name="Document",
            inheritance=None,
            members=[
                WebIDLMember(kind="operation", name="getTitle", idl_type="DOMString"),
            ],
            source_spec="dom",
        )
    ]


@contextmanager
def _frozen_wall_clock(epoch: float):
    """Pin every clock the generator could reach, for the duration of the block.

    Patching the stdlib alone is not enough: the generator used to bind the
    class with `from datetime import datetime`, so the module carries its **own**
    reference and a stdlib patch never reaches it. Both are patched here.
    MUT:clock-shadow  Measured: with only the stdlib patched, restoring the
    original stamp left this test green (2 passed / 2 failed on the header
    tests, this one among the survivors); after shadowing the module binding it
    reds. `test_render_does_not_move_with_the_clock` is the test that flips.
    """
    real_time, real_datetime = time.time, datetime.datetime
    frozen = real_datetime.fromtimestamp(epoch, tz=timezone.utc)

    class _FrozenDateTime(real_datetime):
        @classmethod
        def now(cls, tz=None):
            return frozen if tz is not None else frozen.replace(tzinfo=None)

        @classmethod
        def utcnow(cls):
            return frozen.replace(tzinfo=None)

    # Whatever clock name the module holds, shadow it with the frozen class.
    shadowed = [
        name
        for name in ("datetime", "time")
        if hasattr(generate_browser_wit, name)
    ]
    saved = {name: getattr(generate_browser_wit, name) for name in shadowed}

    time.time = lambda: epoch
    datetime.datetime = _FrozenDateTime
    for name in shadowed:
        current = saved[name]
        setattr(
            generate_browser_wit,
            name,
            _FrozenDateTime if current is real_datetime else (lambda: epoch),
        )
    try:
        yield
    finally:
        time.time = real_time
        datetime.datetime = real_datetime
        for name, value in saved.items():
            setattr(generate_browser_wit, name, value)


class TestGeneratedHeaderIsDeterministic:
    """The generated header must be a function of the corpus, not of the clock.

    It used to carry `datetime.now(timezone.utc)`, so every regeneration
    rewrote all 23 `wit/generated/*.wit` files with a fresh wall-clock stamp -
    23 of the 59 files a full regeneration touches - and no gate could see it,
    because every copy is regenerated in the same run.
    """

    def test_two_renders_are_byte_identical(self) -> None:
        first = generate_domain_wit("dom", _sample_interfaces(), ["dom"])
        second = generate_domain_wit("dom", _sample_interfaces(), ["dom"])
        assert first, "the sample corpus rendered nothing - the test would be vacuous"
        assert first == second

    def test_render_does_not_move_with_the_clock(self) -> None:
        """Two different wall-clock instants must render the same bytes."""
        with _frozen_wall_clock(1_700_000_000):
            first = generate_domain_wit("dom", _sample_interfaces(), ["dom"])
        with _frozen_wall_clock(1_900_000_000):
            second = generate_domain_wit("dom", _sample_interfaces(), ["dom"])
        assert first
        assert first == second

    def test_header_carries_no_wall_clock_stamp(self) -> None:
        header = generate_domain_wit("dom", _sample_interfaces(), ["dom"]).splitlines()[:12]
        assert not [line for line in header if line.startswith("/// Generated: ")]
        assert f"/// Version: {WIT_VERSION}" in header

    def test_committed_files_match_the_generator_header(self) -> None:
        """The committed header == what `generate_domain_wit` emits, line for line.

        `wit/generated/` holds two cohorts: the 23 files this generator owns
        (`/// Auto-generated WIT interfaces - domain: ...`) and 7 written by
        `webidl_to_wit.py`, which never carried the stamp. Only the first
        cohort is this module's output, so it is selected by its header, not by
        position.
        MUT:cohort-pin  Measured: restoring the stamp in one owned file
        (`auth.wit`) reds this test with "at index 7 diff"; the count pin and
        the per-file header comparison both have to hold for it to pass.
        """
        generated_dir = (
            Path(__file__).resolve().parent.parent
            / "packages"
            / "browser-worlds"
            / "wit"
            / "generated"
        )
        owned = []
        for path in sorted(generated_dir.glob("*.wit")):
            head = path.read_text(encoding="utf-8").splitlines()[:12]
            if head and head[0].startswith("/// Auto-generated WIT interfaces"):
                owned.append((path, head))

        assert len(owned) == 23, (
            f"expected the 23 generate_browser_wit.py files, found {len(owned)}: "
            f"{[p.name for p, _ in owned]}"
        )

        for path, head in owned:
            domain = path.stem
            expected = generate_domain_wit(
                domain, _sample_interfaces(), ["<specs>"]
            ).splitlines()[:12]
            assert expected, "the sample corpus rendered nothing"
            # `/// Source specs:` is the only header line that depends on the
            # corpus this test cannot load (the WebIDL cache).
            actual_cmp = [
                "/// Source specs: <specs>" if line.startswith("/// Source specs: ") else line
                for line in head
            ]
            expected_cmp = [
                "/// Source specs: <specs>"
                if line.startswith("/// Source specs: ")
                else line
                for line in expected
            ]
            assert actual_cmp == expected_cmp, (
                f"{path.name} header drifted from the generator:\n"
                f"  committed: {actual_cmp}\n  generated: {expected_cmp}"
            )

# ------
# sync_wit handwritten-origin drift gate (#245)
# ------


class TestSyncWitHandwrittenDrift:
    """`sync_wit.py --check` pins the hand-edited origin, not just the copies."""

    HEADER = generate_browser_wit.HANDWRITTEN_COMPOSED_HEADER
    PROBE_WIT = (
        "interface drift-probe {\n    probe: u8;\n}\n"
        "\ninterface drift-probe-two {\n    probe2: u8;\n}\n"
    )

    @pytest.fixture
    def wit_tree(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
        """A minimal handwritten/composed layout with the constants repointed."""
        hw = tmp_path / "wit" / "handwritten"
        composed = tmp_path / "wit" / "composed"
        hw.mkdir(parents=True)
        composed.mkdir(parents=True)
        (hw / "islands.wit").write_text(self.PROBE_WIT, encoding="utf-8")
        blocks = [
            "interface drift-probe {\n    probe: u8;\n}",
            "interface drift-probe-two {\n    probe2: u8;\n}",
        ]
        (composed / "_handwritten.wit").write_text(
            generate_browser_wit.composed_handwritten_content(blocks), encoding="utf-8"
        )
        monkeypatch.setattr(sync_wit, "HANDWRITTEN_DIR", hw)
        monkeypatch.setattr(sync_wit, "COMPOSED_HANDWRITTEN", composed / "_handwritten.wit")
        return tmp_path

    def test_tree_in_sync_is_clean(self, wit_tree: Path) -> None:
        assert sync_wit.handwritten_drift() == ([], None)

    def test_origin_edit_reds_as_a_diverging_composed_copy(
        self, wit_tree: Path
    ) -> None:
        # MUT:wit-handwritten-origin-pin — same interface NAME, changed body:
        # the copy does not match what the origin now says (a rename lands as
        # add + delete instead) and this pin reds on exactly that drift.
        hw = wit_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text(
            "interface drift-probe {\n    probe: u16;\n}\n"
            "\ninterface drift-probe-two {\n    probe2: u8;\n}\n",
            encoding="utf-8",
        )
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_WIT_GEN
        assert len(problems) == 1
        assert "islands.wit" in problems[0]
        assert "interface drift-probe)" in problems[0]
        assert "composed copy diverges" in problems[0]

    def test_origin_block_added_reds_as_a_stale_composed_copy(
        self, wit_tree: Path
    ) -> None:
        hw = wit_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text(
            self.PROBE_WIT + "interface drift-probe-new {\n    probe3: u8;\n}\n",
            encoding="utf-8",
        )
        problems, _ = sync_wit.handwritten_drift()
        assert len(problems) == 1
        assert "origin block missing from the composed copy" in problems[0]
        assert "drift-probe-new" in problems[0]

    def test_empty_origin_reds_and_points_at_version_control(
        self, wit_tree: Path
    ) -> None:
        # MUT:wit-origin-empty-remedy — an empty origin never assumes regeneration
        # can rebuild it; this pin reds if the version-control message moves away.
        (wit_tree / "wit" / "handwritten" / "islands.wit").unlink()
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_RESTORE_ORIGIN
        assert len(problems) == 1
        assert "handwritten origin has no *.wit files" in problems[0]

    def test_composed_blocks_without_origin_reds_when_origin_still_has_others(
        self, wit_tree: Path
    ) -> None:
        # A second origin file keeps the origin non-empty, so the post-hoc
        # diagnosis path (composed block with no origin) is what fires.
        extra = wit_tree / "wit" / "handwritten" / "other.wit"
        extra.write_text("interface other-probe {\n    x: u8;\n}\n", encoding="utf-8")
        (wit_tree / "wit" / "handwritten" / "islands.wit").unlink()
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_WIT_GEN
        assert any("composed block has no handwritten origin" in p for p in problems)
        assert any("interface drift-probe" in p for p in problems)

    def test_duplicate_origin_interfaces_are_named(self, wit_tree: Path) -> None:
        # MUT:wit-origin-duplicate-interfaces — a duplicate name never hides
        # silently; this pin reds if the duplicate report stops naming it.
        hw = wit_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text(
            TestSyncWitHandwrittenDrift.PROBE_WIT
            + "\ninterface drift-probe {\n    probe: u32;\n}\n",
            encoding="utf-8",
        )
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_EDIT_ORIGIN
        assert any(
            "duplicate interface drift-probe in the handwritten origin (occurrence 2)" in p
            for p in problems
        )

    def test_missing_composed_copy_reds(self, wit_tree: Path) -> None:
        (wit_tree / "wit" / "composed" / "_handwritten.wit").unlink()
        problems, remedy = sync_wit.handwritten_drift()
        # tmp trees sit outside the repo root, so the display path is absolute.
        assert remedy == sync_wit.REMEDY_WIT_GEN
        assert len(problems) == 1
        assert problems[0].startswith("missing composed copy: ")
        assert problems[0].endswith("wit/composed/_handwritten.wit")

    def test_ordering_only_drift_falls_back_to_a_named_problem(
        self, wit_tree: Path
    ) -> None:
        composed = wit_tree / "wit" / "composed" / "_handwritten.wit"
        blocks = [
            "interface drift-probe {\n    probe: u8;\n}",
            "interface drift-probe-two {\n    probe2: u8;\n}",
        ]
        composed.write_text(self.HEADER + "\n\n".join(reversed(blocks)) + "\n", encoding="utf-8")
        problems, _ = sync_wit.handwritten_drift()
        assert problems == [
            "composed/_handwritten.wit drifts from the origin in header or block ordering only",
        ]


    def test_zero_interface_origin_reds_and_points_at_version_control(
        self, wit_tree: Path
    ) -> None:
        # MUT:wit-origin-zero-blocks — .wit files that hold no interface never
        # send the reader into a wit-gen loop the generator cannot finish; this
        # pin reds if the zero-block origin stops taking the restore path.
        hw = wit_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text("/// only comments, no interface\n", encoding="utf-8")
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_RESTORE_ORIGIN
        assert len(problems) == 1
        assert "handwritten origin has no interface blocks" in problems[0]

    def test_unreadable_origin_file_is_a_named_problem(self, wit_tree: Path) -> None:
        # MUT:wit-origin-unreadable-named — a non-UTF-8 origin never raises a
        # traceback; this pin reds if the named decode problem disappears.
        hw = wit_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_bytes(b"\xff\xfe\x00")
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_RESTORE_ORIGIN
        assert len(problems) == 1
        assert "cannot read handwritten origin file" in problems[0]
        assert "UnicodeDecodeError" in problems[0]

    def test_generator_broken_api_is_a_named_problem(
        self, wit_tree: Path, monkeypatch: pytest.MonkeyPatch
    ) -> None:
        # MUT:wit-generator-api-typed — a signature break (TypeError) is named
        # like a missing API; narrowing the catch back to AttributeError reds.
        fake = wit_tree / "fake_typed_generator.py"
        fake.write_text(
            "def _extract_interfaces_from_wit(content):\n"
            "    blocks = []\n"
            "    cur = None\n"
            "    for line in content.splitlines():\n"
            "        if line.startswith('interface '):\n"
            "            cur = [line]\n"
            "        elif cur is not None:\n"
            "            cur.append(line)\n"
            "            if line.strip() == '}':\n"
            "                blocks.append('\\n'.join(cur))\n"
            "                cur = None\n"
            "    return blocks\n"
            "\n"
            "def _extract_interface_names(blocks):\n"
            "    return [b.split()[1] for b in blocks]\n"
            "\n"
            "def composed_handwritten_content(blocks, extra):\n"
            "    return '\\n'.join(blocks)\n",
            encoding="utf-8",
        )
        monkeypatch.setattr(sync_wit, "GENERATOR_SCRIPT", fake)
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_FIX_GENERATOR
        assert len(problems) == 1
        assert "generator module API is missing or broken" in problems[0]
        assert "TypeError" in problems[0]

    def test_generator_missing_api_is_a_named_problem(
        self, wit_tree: Path, monkeypatch: pytest.MonkeyPatch
    ) -> None:
        # MUT:wit-generator-api-named — a generator that loads but lacks the
        # extraction API never leaks a traceback; this pin reds when the named
        # problem stops reporting it.
        fake = wit_tree / "fake_generator.py"
        fake.write_text("X = 1\n", encoding="utf-8")
        monkeypatch.setattr(sync_wit, "GENERATOR_SCRIPT", fake)
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_FIX_GENERATOR
        assert len(problems) == 1
        assert "generator module API is missing or broken" in problems[0]
        assert "AttributeError" in problems[0]

    def test_duplicate_composed_interfaces_are_named(self, wit_tree: Path) -> None:
        # MUT:wit-composed-duplicate-interfaces — a duplicated composed block
        # never hides behind the byte diff; this pin reds if it stops naming it.
        composed = wit_tree / "wit" / "composed" / "_handwritten.wit"
        blocks = [
            "interface drift-probe {\n    probe: u8;\n}",
            "interface drift-probe {\n    probe: u8;\n}",
            "interface drift-probe-two {\n    probe2: u8;\n}",
        ]
        composed.write_text(self.HEADER + "\n\n".join(blocks) + "\n", encoding="utf-8")
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_WIT_GEN
        assert any(
            "duplicate interface drift-probe in " in p and "(occurrence 2)" in p
            for p in problems
        )


# MUT:wit-handwritten-origin-pin — the entrypoint gate: a muted drift branch
class TestSyncWitCheckEntrypoint:
    """The `--check` entrypoint itself never lets a muted drift branch through:
    muting the branch reds rc=1 here."""

    @pytest.fixture
    def wired_tree(self, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
        wit_tree = tmp_path / "repo"
        hw = wit_tree / "wit" / "handwritten"
        composed = wit_tree / "wit" / "composed"
        copy = wit_tree / "copy" / "composed"
        hw.mkdir(parents=True)
        composed.mkdir(parents=True)
        copy.mkdir(parents=True)
        (hw / "islands.wit").write_text(TestSyncWitHandwrittenDrift.PROBE_WIT, encoding="utf-8")
        blocks = [
            "interface drift-probe {\n    probe: u8;\n}",
            "interface drift-probe-two {\n    probe2: u8;\n}",
        ]
        expected = generate_browser_wit.composed_handwritten_content(blocks)
        (composed / "_handwritten.wit").write_text(expected, encoding="utf-8")
        shutil.copyfile(composed / "_handwritten.wit", copy / "_handwritten.wit")
        monkeypatch.setattr(sync_wit, "HANDWRITTEN_DIR", hw)
        monkeypatch.setattr(sync_wit, "COMPOSED_HANDWRITTEN", composed / "_handwritten.wit")
        monkeypatch.setattr(sync_wit, "SOURCE", composed)
        monkeypatch.setattr(sync_wit, "copies", lambda: [copy])
        monkeypatch.setattr(sync_wit, "monolithic_drift", lambda: [])
        monkeypatch.setattr(sync_wit, "monolithic_parity", lambda: [])
        return wit_tree

    def test_check_green_reports_the_pinned_origin(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 0
        assert "handwritten origin pinned" in capsys.readouterr().out

    def test_check_reds_and_names_a_drifted_origin(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        hw = wired_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text("interface drift-probe-edited {\n    probe: u8;\n}\n", encoding="utf-8")
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 1
        captured = capsys.readouterr()
        assert "handwritten origin drift detected" in captured.err
        assert "interface drift-probe-edited" in captured.err
        assert "just wit-gen" in captured.err

    def test_check_reports_both_copy_and_origin_drift(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        # MUT:wit-check-reports-both — a single --check never stops at the copy
        # section leaving origin drift unseen; both blocks do appear here.
        copy_file = wired_tree / "copy" / "composed" / "_handwritten.wit"
        copy_file.write_text(copy_file.read_text(encoding="utf-8") + "\n", encoding="utf-8")
        hw = wired_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text("interface drift-probe {\n    probe: u16;\n}\n", encoding="utf-8")
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 1
        err = capsys.readouterr().err
        assert "composed WIT drift detected" in err
        assert "handwritten origin drift detected" in err

    def test_missing_generator_cli_points_at_fixing_the_generator(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        # MUT:wit-generator-remedy-cli — the CLI never offers wit-gen when the
        # generator itself is the broken piece; this pin reds if it does.
        monkeypatch.setattr(sync_wit, "GENERATOR_SCRIPT", wired_tree / "no-such-generator.py")
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 1
        err = capsys.readouterr().err
        assert "fix scripts/generate_browser_wit.py first" in err
        assert "just wit-gen" not in err

    def test_duplicate_origin_cli_points_at_editing_the_origin(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        hw = wired_tree / "wit" / "handwritten" / "islands.wit"
        hw.write_text(
            "interface drift-probe {\n    probe: u8;\n}\n"
            "\ninterface drift-probe-two {\n    probe2: u8;\n}\n"
            "\ninterface drift-probe {\n    probe: u32;\n}\n",
            encoding="utf-8",
        )
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 1
        err = capsys.readouterr().err
        assert "duplicate interface drift-probe in the handwritten origin" in err
        assert "edit the handwritten origin to remove the duplicate" in err

    def test_missing_generator_is_a_named_problem(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch
    ) -> None:
        # MUT:wit-generator-missing-named — a missing generator never raises a
        # traceback; it reds as a named problem here.
        monkeypatch.setattr(sync_wit, "GENERATOR_SCRIPT", wired_tree / "no-such-generator.py")
        problems, remedy = sync_wit.handwritten_drift()
        assert remedy == sync_wit.REMEDY_FIX_GENERATOR
        assert len(problems) == 1
        assert "missing generator script" in problems[0]

    def test_empty_origin_entrypoint_points_at_version_control(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        (wired_tree / "wit" / "handwritten" / "islands.wit").unlink()
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 1
        err = capsys.readouterr().err
        assert "handwritten origin has no *.wit files" in err
        assert "restore it from" in err

    def test_missing_origin_remedy_points_at_version_control(
        self, wired_tree: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
    ) -> None:
        shutil.rmtree(wired_tree / "wit" / "handwritten")
        monkeypatch.setattr(sys, "argv", ["sync_wit.py", "--check"])
        assert sync_wit.main() == 1
        captured = capsys.readouterr()
        assert "restore it from" in captured.err
        assert "cannot recreate it" in captured.err


# Keep sync_wit importable after the sys.path insert above (mirrors the
# generator import): the drift gate reads module-level constants the tests
# monkeypatch per fixture.
import sync_wit  # noqa: E402  (imports scripts/ via sys.path above)
