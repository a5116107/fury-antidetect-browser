// SPDX-License-Identifier: AGPL-3.0-or-later
package org.furybrowser.input;

import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;

/** Length-bounded UTF-8 transport; no command language, log or clipboard. */
public final class InputProtocol {
    public static final int MAGIC=0x46495031, MAX_BYTES=16384, MAX_POINTS=4096;
    public static final int APPLIED=0, NO_EDITOR=1, REJECTED=2, INVALID=3, UNCONFIRMED=4;
    public final byte[] id;
    public final String text;
    private InputProtocol(byte[] id,String text){this.id=id;this.text=text;}

    public static InputProtocol read(DataInputStream source) throws IOException {
        if(source.readInt()!=MAGIC)throw new IOException("protocol");
        byte[] id=new byte[16];source.readFully(id);
        int size=source.readInt();
        if(size<1||size>MAX_BYTES)throw new IOException("size");
        byte[] data=new byte[size];source.readFully(data);
        String text=StandardCharsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT).decode(ByteBuffer.wrap(data)).toString();
        if(text.codePointCount(0,text.length())>MAX_POINTS||text.codePoints().anyMatch(c->
            Character.isISOControl(c)&&c!='\n'&&c!='\r'&&c!='\t'))throw new IOException("text");
        return new InputProtocol(id,text);
    }
    public void reply(DataOutputStream target,int result) throws IOException {
        target.writeInt(MAGIC);target.write(id);target.writeByte(result);target.flush();
    }
    public static boolean trustedPeer(int uid){return uid==0||uid==2000;}
}
