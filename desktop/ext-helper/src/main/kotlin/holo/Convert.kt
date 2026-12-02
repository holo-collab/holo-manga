package holo

import com.googlecode.d2j.Method
import com.googlecode.d2j.dex.Dex2jar
import com.googlecode.d2j.reader.BaseDexFileReader
import com.googlecode.d2j.reader.MultiDexFileReader
import com.googlecode.d2j.reader.Op
import com.googlecode.d2j.visitors.DexClassVisitor
import com.googlecode.d2j.visitors.DexCodeVisitor
import com.googlecode.d2j.visitors.DexFileVisitor
import com.googlecode.d2j.visitors.DexMethodVisitor
import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassVisitor
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.Opcodes
import org.objectweb.asm.Type
import java.io.File
import java.net.URI
import java.nio.file.FileSystems
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

/**
 * Turns an extension's Android code into desktop Java code, written to [jar].
 *
 * Extensions are shrunk by Android's R8, which takes shortcuts Android allows and the
 * JVM does not:
 *
 * - It drops a class's constructor when it only calls its parent's, and builds objects
 *   with `new X` followed by the parent's constructor. The converter turns that into
 *   `new Parent`, the wrong kind of object. [SkippedConstructors] points such calls back
 *   at `X` while reading, and the missing constructors are added to `X` afterwards.
 * - Other shortcuts only upset the JVM's bytecode check, so the helper runs with that
 *   check off for loaded code (`-XX:+UnlockDiagnosticVMOptions -XX:-BytecodeVerificationRemote`).
 *   Nothing may rely on it: the converter's guessed stack maps are dropped, classes are
 *   marked as Java 5 code (which needs none), and stack and local sizes are recomputed.
 */
/**
 * The converter's version, sent to the app when the helper starts. Bump it whenever a
 * change here alters the converted code, so extensions converted before are redone.
 * 1: first version; 2: interface calls marked; 3: network clients built through holo.Net.
 */
const val CONVERTER_VERSION = 3

fun convert(apk: File, jar: File): String {
    jar.parentFile?.mkdirs()
    val raw = File(jar.path + ".raw")
    raw.delete()
    val skipped = SkippedConstructors()
    val reader = MultiDexFileReader.open(apk.readBytes())
    FileSystems.newFileSystem(URI.create("jar:" + raw.toURI()), mapOf("create" to "true")).use { fs ->
        Dex2jar.from(skipped.fixing(reader)).reUseReg(false).topoLogicalSort().skipDebug(false)
            .dontSanitizeNames(true).to(fs.getPath("/"))
    }
    jar.delete()
    ZipFile(raw).use { zin ->
        // The extension's own interfaces, so calls on them can be marked as such.
        val ownInterfaces = HashSet<String>()
        for (e in zin.entries()) {
            if (!e.name.endsWith(".class")) continue
            val r = ClassReader(zin.getInputStream(e).readBytes())
            if (r.access and Opcodes.ACC_INTERFACE != 0) ownInterfaces.add(r.className)
        }
        ZipOutputStream(jar.outputStream().buffered()).use { zout ->
            for (e in zin.entries()) {
                if (e.isDirectory) continue
                val bytes = zin.getInputStream(e).readBytes()
                zout.putNextEntry(ZipEntry(e.name))
                zout.write(if (e.name.endsWith(".class")) finish(bytes, skipped) { it in ownInterfaces } else bytes)
                zout.closeEntry()
            }
            // On Android an extension can read the other files in its package (translations,
            // pictures) through its class loader; keep them next to the code.
            ZipFile(apk).use { apkZip ->
                for (e in apkZip.entries()) {
                    val n = e.name
                    if (e.isDirectory || n.endsWith(".dex") || n.startsWith("META-INF/")) continue
                    zout.putNextEntry(ZipEntry(n))
                    apkZip.getInputStream(e).use { it.copyTo(zout) }
                    zout.closeEntry()
                }
            }
        }
    }
    raw.delete()
    if (skipped.added.isNotEmpty()) System.err.println("I/Convert: put back ${skipped.added.size} skipped constructors")
    return jar.path
}

/** A constructor R8 removed from [owner], to be rebuilt as a call to [parent]'s. */
data class Skipped(val owner: String, val desc: String, val parent: String)

class SkippedConstructors {
    /** By class (JVM internal name): the constructors it needs back. */
    val added = java.util.concurrent.ConcurrentHashMap.newKeySet<Skipped>()

    fun fixing(inner: BaseDexFileReader): BaseDexFileReader = object : BaseDexFileReader by inner {
        override fun accept(dv: DexFileVisitor) = inner.accept(wrap(dv))
        override fun accept(dv: DexFileVisitor, config: Int) = inner.accept(wrap(dv), config)
        override fun accept(dv: DexFileVisitor, classIdx: Int, config: Int) = inner.accept(wrap(dv), classIdx, config)
    }

    private fun wrap(dv: DexFileVisitor) = object : DexFileVisitor(dv) {
        override fun visit(access: Int, className: String?, superClass: String?, interfaces: Array<out String>?): DexClassVisitor? {
            val cv = super.visit(access, className, superClass, interfaces) ?: return null
            return object : DexClassVisitor(cv) {
                override fun visitMethod(access: Int, method: Method?): DexMethodVisitor? {
                    val mv = super.visitMethod(access, method) ?: return null
                    return object : DexMethodVisitor(mv) {
                        override fun visitCode(): DexCodeVisitor? = super.visitCode()?.let { Retarget(it) }
                    }
                }
            }
        }
    }

    /**
     * Follows which register holds a fresh `new X`, and when that object is set up with
     * another class's constructor, calls `X`'s instead (added back later by [finish]).
     */
    private inner class Retarget(inner: DexCodeVisitor) : DexCodeVisitor(inner) {
        private val fresh = HashMap<Int, String>()

        override fun visitTypeStmt(op: Op, a: Int, b: Int, type: String) {
            if (op == Op.NEW_INSTANCE) fresh[a] = type else fresh.remove(a)
            super.visitTypeStmt(op, a, b, type)
        }

        override fun visitStmt2R(op: Op, a: Int, b: Int) {
            if (op == Op.MOVE_OBJECT || op == Op.MOVE_OBJECT_FROM16 || op == Op.MOVE_OBJECT_16) {
                fresh[b]?.let { fresh[a] = it } ?: fresh.remove(a)
            } else {
                fresh.remove(a)
            }
            super.visitStmt2R(op, a, b)
        }

        override fun visitMethodStmt(op: Op, args: IntArray, method: Method) {
            var m = method
            if ((op == Op.INVOKE_DIRECT || op == Op.INVOKE_DIRECT_RANGE) && method.name == "<init>" && args.isNotEmpty()) {
                val made = fresh.remove(args[0])
                if (made != null && made != method.owner) {
                    m = Method(made, "<init>", method.parameterTypes, method.returnType)
                    added.add(Skipped(internal(made), Type.getMethodDescriptor(Type.VOID_TYPE, *method.parameterTypes.map { Type.getType(it) }.toTypedArray()), internal(method.owner)))
                }
            }
            super.visitMethodStmt(op, args, m)
        }
    }

    private fun internal(dexType: String) = Type.getType(dexType).internalName
}

/** Whether the helper's libraries (Kotlin, kotlinx, OkHttp...) have [name] as an interface. */
private val libraryInterfaces = java.util.concurrent.ConcurrentHashMap<String, Boolean>()

private fun isLibraryInterface(name: String): Boolean = libraryInterfaces.getOrPut(name) {
    try {
        Class.forName(name.replace('/', '.'), false, Host::class.java.classLoader).isInterface
    } catch (_: Throwable) {
        false
    }
}

/**
 * Marks a class as Java 5 code, recomputes its sizes, adds back its skipped constructors,
 * sends its network client builds through holo.Net, and marks static and direct calls
 * on interfaces as interface calls. Android accepts
 * them unmarked (kotlinx's `Job.cancel$default`); the JVM refuses to run them.
 * [ownInterface] says which of the extension's own classes are interfaces.
 */
internal fun finish(bytes: ByteArray, skipped: SkippedConstructors, ownInterface: (String) -> Boolean): ByteArray {
    val writer = ClassWriter(ClassWriter.COMPUTE_MAXS)
    var name = ""
    val have = HashSet<String>()
    val visitor = object : ClassVisitor(Opcodes.ASM9, writer) {
        override fun visit(version: Int, access: Int, n: String, signature: String?, superName: String?, interfaces: Array<out String>?) {
            name = n
            super.visit(Opcodes.V1_5, access, n, signature, superName, interfaces)
        }

        override fun visitMethod(access: Int, n: String, desc: String, signature: String?, exceptions: Array<out String>?): org.objectweb.asm.MethodVisitor {
            if (n == "<init>") have.add(desc)
            return object : org.objectweb.asm.MethodVisitor(Opcodes.ASM9, super.visitMethod(access, n, desc, signature, exceptions)) {
                override fun visitMethodInsn(opcode: Int, owner: String, name: String, descriptor: String, isInterface: Boolean) {
                    if (opcode == Opcodes.INVOKEVIRTUAL && owner == "okhttp3/OkHttpClient\$Builder" && name == "build" && descriptor == "()Lokhttp3/OkHttpClient;") {
                        // So the helper's last network step stays last (see holo.Net).
                        super.visitMethodInsn(Opcodes.INVOKESTATIC, "holo/Net", "build", "(Lokhttp3/OkHttpClient\$Builder;)Lokhttp3/OkHttpClient;", false)
                        return
                    }
                    val marked = isInterface || (opcode == Opcodes.INVOKESTATIC || opcode == Opcodes.INVOKESPECIAL) &&
                        (ownInterface(owner) || isLibraryInterface(owner))
                    super.visitMethodInsn(opcode, owner, name, descriptor, marked)
                }
            }
        }

        override fun visitEnd() {
            for (s in skipped.added) {
                if (s.owner != name || !have.add(s.desc)) continue
                val mv = cv.visitMethod(Opcodes.ACC_PUBLIC or Opcodes.ACC_SYNTHETIC, "<init>", s.desc, null, null)
                mv.visitCode()
                mv.visitVarInsn(Opcodes.ALOAD, 0)
                var slot = 1
                for (t in Type.getArgumentTypes(s.desc)) {
                    mv.visitVarInsn(t.getOpcode(Opcodes.ILOAD), slot)
                    slot += t.size
                }
                mv.visitMethodInsn(Opcodes.INVOKESPECIAL, s.parent, "<init>", s.desc, false)
                mv.visitInsn(Opcodes.RETURN)
                mv.visitMaxs(0, 0)
                mv.visitEnd()
            }
            super.visitEnd()
        }
    }
    ClassReader(bytes).accept(visitor, ClassReader.SKIP_FRAMES)
    return writer.toByteArray()
}
