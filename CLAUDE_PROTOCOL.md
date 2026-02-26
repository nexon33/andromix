/// This shows what Claude expects vs what we might be sending

// ✅ CORRECT conversation structure:
[
  {
    "role": "assistant",
    "content": [
      {"type": "text", "text": "I'll help you read that file."},
      {
        "type": "tool_use",
        "id": "toolu_01PMy123456789abcdef",
        "name": "Read", 
        "input": {"file_path": "/tmp/test.txt"}
      }
    ]
  },
  {
    "role": "user",
    "content": [
      {
        "type": "tool_result",
        "tool_use_id": "toolu_01PMy123456789abcdef",  // ← MUST match exactly
        "content": [{"type": "text", "text": "File contents here"}]
      }
    ]
  }
]

// ❌ BROKEN - what we might be accidentally sending:
[
  {
    "role": "assistant", 
    "content": [
      {"type": "text", "text": "I'll help you read that file."}
      // Missing the tool_use block!
    ]
  },
  {
    "role": "user",
    "content": [
      {
        "type": "tool_result",
        "tool_use_id": "toolu_01PMy123456789abcdef",  // ← No matching tool_use!
        "content": [{"type": "text", "text": "File contents here"}]
      }
    ]
  }
]