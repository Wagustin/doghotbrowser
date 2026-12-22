import asyncio
import json
import sys

import httpx2
from mcp import Client
from mcp.client.streamable_http import streamable_http_client

AGENT_TOKEN = "wave8-agent-test-token-000000000000"
EXPECTED_TOOLS = ["searchTools", "query", "execute"]


def describe(error):
    nested = getattr(error, "exceptions", None)
    if nested:
        return [line for sub in nested for line in describe(sub)]
    return [f"{type(error).__name__}: {error}"]


async def check(url):
    report = {"url": url}
    http = httpx2.AsyncClient(headers={"Authorization": f"Bearer {AGENT_TOKEN}"})
    passed = False
    try:
        transport = streamable_http_client(url, http_client=http)
        async with Client(transport) as client:
            listed = await client.list_tools()
            names = [tool.name for tool in listed.tools]
            report["tools"] = names
            called = await client.call_tool("query", {"code": "return doghot.view({ mode: 'compact' });"})
            text = "".join(getattr(block, "text", "") for block in called.content)
            report["view_is_error"] = bool(called.is_error)
            report["view_text_chars"] = len(text)
            # Code Mode lists three tools; the e2e server runs in classic mode.
            listed_ok = names == EXPECTED_TOOLS or {"view", "navigate", "click"} <= set(names)
            passed = (listed_ok and not called.is_error
                      and bool(text))
    except Exception as error:
        report["error"] = describe(error)
    finally:
        await http.aclose()
    report["ok"] = passed
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return passed


if __name__ == "__main__":
    url = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:7300/mcp"
    sys.exit(0 if asyncio.run(check(url)) else 1)
