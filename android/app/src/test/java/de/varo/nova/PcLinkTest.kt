package de.varo.nova

import org.junit.Assert.assertEquals
import org.junit.Test
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPair
import java.security.interfaces.ECPublicKey
import java.security.spec.ECPrivateKeySpec

/** Schlüsseltausch beim Koppeln: muss genau das ergeben, was der PC rechnet (link.rs pairing_key_same_as_app). */
class PcLinkTest {
    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }
    private fun unhex(s: String) = ByteArray(s.length / 2) { s.substring(it * 2, it * 2 + 2).toInt(16).toByte() }

    @Test fun sameKeyAsPc() {
        val tmp = RelayCrypto.newKeyPair()
        val params = (tmp.public as ECPublicKey).params
        val priv = KeyFactory.getInstance("EC").generatePrivate(ECPrivateKeySpec(BigInteger(1, ByteArray(32) { 0x11 }), params))
        val own = KeyPair(tmp.public, priv)
        val pcPub = unhex("04d65a93977caa3d1b081852ff57a79e465f1660577304baead505dd3a48589cf350185e895372df6221ea3a137557e473fddb6755f05bd507c3c533fce9c91285")
        val key = RelayCrypto.pairingKey(RelayCrypto.sharedSecret(own, pcPub), "123456")
        assertEquals("ae0c02dd377ce98d21bd520d8929e0e79850e1871ec71a41b4dfacbe6ae3652f", hex(key))
    }

    /** Prüfzahl beim Koppeln ohne Code: gleich wie am PC (link.rs pruefzahl_same_as_app). */
    @Test fun sameCheckNumberAsPc() {
        val pcPub = unhex("04d65a93977caa3d1b081852ff57a79e465f1660577304baead505dd3a48589cf350185e895372df6221ea3a137557e473fddb6755f05bd507c3c533fce9c91285")
        assertEquals("0091", RelayCrypto.pruefzahl(byteArrayOf(1, 2, 3), pcPub))
    }
}
