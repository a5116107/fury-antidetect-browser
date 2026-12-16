// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.InetSocketAddress;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.security.cert.X509Certificate;
import java.util.HashMap;
import java.util.Locale;
import java.util.UUID;
import javax.net.ssl.SSLContext;
import javax.net.ssl.SSLParameters;
import javax.net.ssl.SSLSocket;
import javax.net.ssl.TrustManager;
import javax.net.ssl.X509TrustManager;
import org.json.JSONObject;

/** Exactly one TLS connection/request. Even a lost POST response is never replayed. */
final class ApiClient {
    static final class Problem extends Exception {
        private static final long serialVersionUID = 1L;
        final int status;
        Problem(int status, String message) { super(message); this.status = status; }
    }

    static JSONObject request(Node node, String method, String path) throws Exception {
        return request(node,method,path,null);
    }

    static JSONObject request(Node node, String method, String path, String etag) throws Exception {
        if (!ApiPolicy.route(method, path)) throw new IllegalArgumentException("请求不在移动管理权限范围");
        boolean deviceWrite=method.equals("POST")&&path.startsWith("/v1/devices/");
        if(deviceWrite)ApiPolicy.etag(etag);
        else if(etag!=null)throw new IllegalArgumentException("此操作不接受设备版本参数");
        URI uri = ApiPolicy.endpoint(node.url);
        SSLContext tls = SSLContext.getInstance("TLS");
        tls.init(null, new TrustManager[]{new X509TrustManager() {
            public X509Certificate[] getAcceptedIssuers() { return new X509Certificate[0]; }
            public void checkClientTrusted(X509Certificate[] chain, String auth) throws java.security.cert.CertificateException {
                throw new java.security.cert.CertificateException("Client certificates are not used");
            }
            public void checkServerTrusted(X509Certificate[] chain, String auth) throws java.security.cert.CertificateException {
                try {
                    if (chain.length == 0) throw new Exception();
                    chain[0].checkValidity();
                    if (!ApiPolicy.samePin(chain[0].getEncoded(), node.pin)) throw new Exception();
                } catch (Exception error) {
                    throw new java.security.cert.CertificateException("证书已变化或过期，请核对主机指纹后重新配对");
                }
            }
        }}, new SecureRandom());
        int port = uri.getPort() < 0 ? 443 : uri.getPort();
        try (java.net.Socket transport = new java.net.Socket()) {
            transport.connect(new InetSocketAddress(uri.getHost(), port), 5000);
            try (SSLSocket socket = (SSLSocket) tls.getSocketFactory().createSocket(transport,uri.getHost(),port,true)) {
            socket.setSoTimeout(12000);
            socket.setEnabledProtocols(java.util.Arrays.stream(socket.getSupportedProtocols())
                .filter(p -> p.equals("TLSv1.2") || p.equals("TLSv1.3")).toArray(String[]::new));
            SSLParameters parameters = socket.getSSLParameters();
            parameters.setEndpointIdentificationAlgorithm("HTTPS");
            socket.setSSLParameters(parameters);
            socket.startHandshake();
            String body = method.equals("POST") ? "{}" : "";
            String head = method + " " + path + " HTTP/1.1\r\nHost: " + uri.getRawAuthority()
                    + "\r\nAuthorization: Bearer " + node.token + "\r\nConnection: close\r\n";
            if(deviceWrite)head += "If-Match: "+etag+"\r\n";
            if (method.equals("POST")) head += "Content-Type: application/json\r\nContent-Length: 2\r\nIdempotency-Key: " + UUID.randomUUID() + "\r\n";
            socket.getOutputStream().write((head + "\r\n" + body).getBytes(StandardCharsets.UTF_8));
            socket.getOutputStream().flush();
            // The node verifies its pinned SDK before a saved device start.
            socket.setSoTimeout(deviceWrite && path.endsWith("/start") ? 100000 : 12000);
            InputStream input = socket.getInputStream();
            ByteArrayOutputStream header = new ByteArrayOutputStream();
            int tail = 0;
            while (tail != 0x0d0a0d0a) {
                int next = input.read();
                if (next < 0 || header.size() >= 16384) throw new Problem(0, "节点响应中断，请刷新状态");
                header.write(next); tail = (tail << 8) | next;
            }
            socket.setSoTimeout(12000);
            String[] lines = header.toString("US-ASCII").split("\r\n");
            if (!lines[0].matches("HTTP/1\\.[01] [0-9]{3}.*")) throw new Problem(0, "节点返回了无效响应");
            int status = Integer.parseInt(lines[0].split(" ")[1]);
            HashMap<String,String> fields = new HashMap<>();
            for (int i = 1; i < lines.length; i++) {
                int colon = lines[i].indexOf(':');
                if (colon < 1) throw new Problem(0, "节点响应格式有误");
                String key = lines[i].substring(0, colon).toLowerCase(Locale.ROOT);
                if (fields.put(key, lines[i].substring(colon + 1).trim()) != null) throw new Problem(0, "节点响应存在重复字段");
            }
            if (status >= 300 && status < 400) throw new Problem(status, "节点发生重定向，请核对连接地址");
            if (fields.containsKey("transfer-encoding")) throw new Problem(0, "TLS 入口需返回明确的响应长度");
            int length = Integer.parseInt(fields.getOrDefault("content-length", "-1"));
            if (length < 0 || length > 8 * 1024 * 1024) throw new Problem(0, "节点响应超过管理端界限");
            byte[] bytes = new byte[length];
            int count = 0;
            while (count < length) {
                int size = input.read(bytes, count, length - count);
                if (size < 0) throw new Problem(0, "响应未完整收到，请刷新状态");
                count += size;
            }
            JSONObject reply = new JSONObject(new String(bytes, StandardCharsets.UTF_8));
            if (status != 200 && !(deviceWrite && status == 202)) {
                throw new Problem(status, ApiPolicy.problem(status,method.equals("POST"),reply.optString("code")));
            }
            if (!reply.optBoolean("ok")) throw new Problem(0, "节点响应缺少确认状态");
            return reply;
            }
        }
    }
}
