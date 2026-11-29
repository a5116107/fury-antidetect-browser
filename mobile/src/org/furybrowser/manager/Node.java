// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

import org.json.JSONObject;

final class Node {
    final String name, url, pin, token, id;
    Node(String name, String url, String pin, String token, String id) {
        this.name = name.trim();
        if (this.name.isEmpty() || this.name.length() > 80) throw new IllegalArgumentException("节点名称需要 1–80 个字");
        this.url = ApiPolicy.endpoint(url).toString();
        this.pin = ApiPolicy.fingerprint(pin);
        this.token = token.isEmpty() ? "" : ApiPolicy.token(token);
        this.id = id;
    }
    Node authenticated(String id) { return new Node(name, url, pin, token, id); }
    Node withoutToken() { return new Node(name, url, pin, "", id); }
    JSONObject metadata() throws Exception {
        return new JSONObject().put("name", name).put("url", url).put("pin", pin).put("id", id);
    }
    static Node from(JSONObject value, String token) {
        return new Node(value.optString("name"), value.optString("url"), value.optString("pin"), token, value.optString("id"));
    }
}
