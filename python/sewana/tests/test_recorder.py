from sewana.testing.fake_models import Script, arg_chunks, text_chunks
from sewana.testing.recorder import Normalizer, _messages_after


def test_normalizer_maps_ids_stably():
    n = Normalizer()
    a = n({"type": "TEXT_MESSAGE_START", "messageId": "x9", "timestamp": 1})
    b = n({"type": "TOOL_CALL_START", "toolCallId": "c7", "parentMessageId": "x9"})
    c = n({"type": "MESSAGES_SNAPSHOT", "messages": [{"id": "x9", "toolCalls": [{"id": "c7"}]}]})
    assert a == {"type": "TEXT_MESSAGE_START", "messageId": "msg-1"}
    assert b == {"type": "TOOL_CALL_START", "toolCallId": "call-1", "parentMessageId": "msg-1"}
    assert c["messages"][0] == {"id": "msg-1", "toolCalls": [{"id": "call-1"}]}


def test_chunks_reassemble():
    text = "It's  sunny\nand 32°C."
    assert "".join(text_chunks(text)) == text
    assert "".join(arg_chunks({"city": "Bangkok"})) == '{"city": "Bangkok"}'


def test_script_cycles():
    s = Script([{"text": "a"}, {"text": "b"}])
    assert [s.next_turn()["text"] for _ in range(3)] == ["a", "b", "a"]


def test_messages_rebuilt_from_events():
    events = [
        {"type": "TEXT_MESSAGE_START", "messageId": "m1"},
        {
            "type": "TOOL_CALL_START",
            "toolCallId": "c1",
            "toolCallName": "f",
            "parentMessageId": "m1",
        },
        {"type": "TOOL_CALL_ARGS", "toolCallId": "c1", "delta": '{"a":'},
        {"type": "TOOL_CALL_ARGS", "toolCallId": "c1", "delta": "1}"},
        {"type": "TOOL_CALL_RESULT", "toolCallId": "c1", "messageId": "t1", "content": "ok"},
        {"type": "TEXT_MESSAGE_START", "messageId": "m2", "subagentRunId": "s"},
    ]
    msgs = _messages_after(events, [{"id": "u", "role": "user", "content": "hi"}])
    assert msgs == [
        {"id": "u", "role": "user", "content": "hi"},
        {
            "id": "m1",
            "role": "assistant",
            "toolCalls": [
                {"id": "c1", "type": "function", "function": {"name": "f", "arguments": '{"a":1}'}}
            ],
        },
        {"id": "t1", "role": "tool", "toolCallId": "c1", "content": "ok"},
    ]
