// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
//
// Reads every conformance document with the generated models, writes it back, and checks nothing
// was lost or changed. Run by kit/sdui/gen/verify/verify.sh.
import com.wittywilla.sdui.SduiDocument
import kotlinx.serialization.json.*
import java.io.File
import kotlin.system.exitProcess

fun same(a: JsonElement?, b: JsonElement?): Boolean = when {
    a is JsonObject && b is JsonObject -> a.keys == b.keys && a.keys.all { same(a[it], b[it]) }
    a is JsonArray && b is JsonArray -> a.size == b.size && a.indices.all { same(a[it], b[it]) }
    a is JsonPrimitive && b is JsonPrimitive ->
        a == b || (!a.isString && !b.isString && a.doubleOrNull != null && a.doubleOrNull == b.doubleOrNull)
    else -> false
}

fun main(args: Array<String>) {
    val json = Json { explicitNulls = false }
    var documents = 0
    var failed = 0
    for (file in File(args[0]).listFiles()!!.filter { it.extension == "json" }.sorted()) {
        val expected = (json.parseToJsonElement(file.readText()) as? JsonObject)?.get("expected") as? JsonObject ?: continue
        if (expected["notFound"]?.jsonPrimitive?.booleanOrNull == true) continue
        val document = expected["document"] as? JsonObject ?: continue
        documents++
        try {
            val back = json.encodeToJsonElement(SduiDocument.serializer(), json.decodeFromJsonElement(SduiDocument.serializer(), document))
            if (!same(document, back)) { failed++; println("${file.name}: changed by a round trip") }
        } catch (e: Exception) { failed++; println("${file.name}: ${e.message}") }
    }
    println("kotlin: $documents documents, $failed failed")
    if (failed > 0 || documents < 100) exitProcess(1)
}
