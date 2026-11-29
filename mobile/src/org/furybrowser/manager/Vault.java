// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.manager;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import org.json.JSONObject;

final class Vault {
    private static final String ALIAS = "fury-manager-node";
    private final SharedPreferences preferences;
    Vault(Context context) { preferences = context.getSharedPreferences("connection", Context.MODE_PRIVATE); }

    private SecretKey key() throws Exception {
        KeyStore keys = KeyStore.getInstance("AndroidKeyStore"); keys.load(null);
        if (keys.containsAlias(ALIAS)) return (SecretKey) keys.getKey(ALIAS, null);
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        return generator.generateKey();
    }
    private byte[] aad(Node node) { return (node.url + "\n" + node.id + "\n" + node.pin).getBytes(StandardCharsets.UTF_8); }
    void save(Node node) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding"); cipher.init(Cipher.ENCRYPT_MODE, key()); cipher.updateAAD(aad(node));
        String encrypted = Base64.encodeToString(cipher.doFinal(node.token.getBytes(StandardCharsets.US_ASCII)), Base64.NO_WRAP);
        if (!preferences.edit().putString("node", node.metadata().toString()).putString("secret", encrypted)
                .putString("iv", Base64.encodeToString(cipher.getIV(), Base64.NO_WRAP)).commit()) throw new Exception("连接保存失败");
    }
    Node metadata() throws Exception {
        String value = preferences.getString("node", "");
        return value.isEmpty() ? null : Node.from(new JSONObject(value), "");
    }
    Node load() throws Exception {
        Node node = metadata(); if (node == null || !preferences.contains("secret")) return node;
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(128, Base64.decode(preferences.getString("iv", ""), Base64.NO_WRAP)));
        cipher.updateAAD(aad(node));
        return Node.from(node.metadata(), new String(cipher.doFinal(Base64.decode(preferences.getString("secret", ""), Base64.NO_WRAP)), StandardCharsets.US_ASCII));
    }
    void disconnect() throws Exception {
        if (!preferences.edit().remove("secret").remove("iv").remove("cache").commit()) throw new Exception("本机凭据清除失败");
        KeyStore keys = KeyStore.getInstance("AndroidKeyStore"); keys.load(null); keys.deleteEntry(ALIAS);
    }
    void forget() throws Exception {
        disconnect();
        if(!preferences.edit().remove("node").commit())throw new Exception("节点记录清除失败");
    }
    JSONObject cache() throws Exception { return new JSONObject(preferences.getString("cache", "{}")); }
    void cache(JSONObject value) { preferences.edit().putString("cache", value.toString()).apply(); }
}
