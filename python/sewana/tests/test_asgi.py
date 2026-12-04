from sewana.adapters._asgi import SSEDecoder


def test_sse_decoder_handles_split_frames_and_crlf():
    decoder = SSEDecoder()
    assert decoder.feed(b'data: {"a"') == []
    assert decoder.feed(b": 1}\r\n\r\ndata: x\n") == ['{"a": 1}']
    assert decoder.feed(b"data: y\n\n: comment\n\n") == ["x\ny"]
    assert decoder.finish() == []


def test_sse_decoder_handles_split_utf8():
    decoder = SSEDecoder()
    payload = "data: 32°C\n\n".encode()
    cut = payload.index("°".encode()) + 1
    assert decoder.feed(payload[:cut]) == []
    assert decoder.feed(payload[cut:]) == ["32°C"]
