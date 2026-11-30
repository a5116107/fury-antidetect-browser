// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.input;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public final class InputProtocolTest {
    static byte[] frame(byte[] body) throws Exception {
        ByteArrayOutputStream buffer=new ByteArrayOutputStream();DataOutputStream out=new DataOutputStream(buffer);
        out.writeInt(InputProtocol.MAGIC);out.write(new byte[16]);out.writeInt(body.length);out.write(body);return buffer.toByteArray();
    }
    static InputProtocol read(byte[] data)throws Exception{return InputProtocol.read(new DataInputStream(new ByteArrayInputStream(data)));}
    static void reject(byte[] data)throws Exception{try{read(data);throw new AssertionError("invalid data accepted");}catch(IOException expected){}}
    public static void main(String[] args)throws Exception {
        String text="中文 日本語 العربية café 🙂\n\t\r 'quotes' $(); \\ %s";
        if(!text.equals(read(frame(text.getBytes(StandardCharsets.UTF_8))).text))throw new AssertionError("UTF-8 changed");
        reject(frame(new byte[]{(byte)0xc0,(byte)0x80}));reject(frame(new byte[]{0}));reject(frame(new byte[0]));
        reject(frame("x".repeat(4097).getBytes(StandardCharsets.UTF_8)));reject(frame("🙂".repeat(4097).getBytes(StandardCharsets.UTF_8)));
        byte[] valid=frame(text.getBytes(StandardCharsets.UTF_8));reject(Arrays.copyOf(valid,valid.length-1));valid[0]=0;reject(valid);
        String boundary="🙂".repeat(4096);if(!read(frame(boundary.getBytes(StandardCharsets.UTF_8))).text.equals(boundary))throw new AssertionError("boundary");
        if(!InputProtocol.trustedPeer(0)||!InputProtocol.trustedPeer(2000)||InputProtocol.trustedPeer(10000)||InputProtocol.trustedPeer(-1))throw new AssertionError("peer UID");
        ByteArrayOutputStream reply=new ByteArrayOutputStream();read(frame("ok".getBytes(StandardCharsets.UTF_8))).reply(new DataOutputStream(reply),InputProtocol.APPLIED);
        if(reply.size()!=21)throw new AssertionError("response bounds");
        System.out.println("INPUT_PROTOCOL: PASS (exact multilingual UTF-8, limits, invalid encoding, truncated frames, UID boundary, acknowledgements)");
    }
}
