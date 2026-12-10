package tachiyomi.core.common.util.lang

import kotlinx.coroutines.suspendCancellableCoroutine
import rx.Observable
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

suspend fun <T> Observable<T>.awaitSingle(): T = suspendCancellableCoroutine { cont ->
    val subscriber = object : rx.Subscriber<T>() {
        override fun onNext(value: T) { if (cont.isActive) cont.resume(value) }
        override fun onError(error: Throwable) { if (cont.isActive) cont.resumeWithException(error) }
        override fun onCompleted() = Unit
    }
    // Subscription can execute a synchronous HTTP call before subscribe returns.
    cont.invokeOnCancellation { subscriber.unsubscribe() }
    if (cont.isActive) single().subscribe(subscriber)
}
