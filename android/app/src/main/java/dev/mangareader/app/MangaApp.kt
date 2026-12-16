package dev.mangareader.app

import android.app.Application
import android.content.Context
import eu.kanade.tachiyomi.network.JavaScriptEngine
import eu.kanade.tachiyomi.network.NetworkHelper
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.json.Json
import kotlinx.serialization.protobuf.ProtoBuf
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.InjektModule
import uy.kohesive.injekt.api.InjektRegistrar
import uy.kohesive.injekt.api.addSingleton
import uy.kohesive.injekt.api.addSingletonFactory

class MangaApp : Application() {
    lateinit var networkHelper: NetworkHelper
        private set

    @OptIn(ExperimentalSerializationApi::class)
    override fun onCreate() {
        super.onCreate()
        if (android.os.Build.VERSION.SDK_INT < 29) {
            runCatching {
                java.security.Security.insertProviderAt(org.conscrypt.Conscrypt.newProvider(), 1)
            }
        }
        networkHelper = NetworkHelper(this)
        val app = this
        val jsEngine = JavaScriptEngine(this)
        val json = Json {
            ignoreUnknownKeys = true
            explicitNulls = false
        }
        val protoBuf: ProtoBuf = ProtoBuf { }

        Injekt.importModule(object : InjektModule {
            override fun InjektRegistrar.registerInjectables() {
                addSingleton<Application>(app)
                addSingleton<Context>(app)
                addSingleton<NetworkHelper>(networkHelper)
                addSingleton<JavaScriptEngine>(jsEngine)
                addSingleton<Json>(json)
                addSingleton<ProtoBuf>(protoBuf)
            }
        })
    }
}
