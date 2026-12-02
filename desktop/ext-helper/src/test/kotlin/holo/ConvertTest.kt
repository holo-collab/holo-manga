package holo

import com.googlecode.d2j.Method
import com.googlecode.d2j.reader.BaseDexFileReader
import com.googlecode.d2j.reader.Op
import com.googlecode.d2j.visitors.DexClassVisitor
import com.googlecode.d2j.visitors.DexCodeVisitor
import com.googlecode.d2j.visitors.DexFileVisitor
import com.googlecode.d2j.visitors.DexMethodVisitor
import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.Opcodes
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class ConvertTest {
    /** Feeds one constructor's code through [SkippedConstructors] and records the calls it passes on. */
    private fun run(code: (DexCodeVisitor) -> Unit): Pair<List<String>, Set<Skipped>> {
        val calls = mutableListOf<String>()
        val recorder = object : DexFileVisitor() {
            override fun visit(access: Int, name: String?, superName: String?, interfaces: Array<out String>?) = object : DexClassVisitor() {
                override fun visitMethod(access: Int, method: Method?) = object : DexMethodVisitor() {
                    override fun visitCode() = object : DexCodeVisitor() {
                        override fun visitMethodStmt(op: Op, args: IntArray, method: Method) {
                            calls += "${method.owner}.${method.name}${method.desc}"
                        }
                    }
                }
            }
        }
        val drive: (DexFileVisitor) -> Unit = { dv ->
            val cv = dv.visit(Opcodes.ACC_PUBLIC, "Lg3;", "Ljava/lang/Object;", null)!!
            val mv = cv.visitMethod(Opcodes.ACC_PUBLIC, Method("Lg3;", "<init>", arrayOf(), "V"))!!
            code(mv.visitCode()!!)
        }
        val fake = object : BaseDexFileReader {
            override fun getDexVersion() = 35
            override fun accept(dv: DexFileVisitor) = drive(dv)
            override fun getClassNames() = listOf("Lg3;")
            override fun accept(dv: DexFileVisitor, config: Int) = drive(dv)
            override fun accept(dv: DexFileVisitor, classIdx: Int, config: Int) = drive(dv)
        }
        val skipped = SkippedConstructors()
        skipped.fixing(fake).accept(recorder)
        return calls to skipped.added.toSet()
    }

    @Test
    fun a_new_object_set_up_with_its_parents_constructor_is_made_as_its_own_class() {
        val (calls, added) = run { c ->
            c.visitTypeStmt(Op.NEW_INSTANCE, 0, 0, "Ld3;")
            c.visitMethodStmt(Op.INVOKE_DIRECT, intArrayOf(0), Method("Ljava/lang/Object;", "<init>", arrayOf(), "V"))
        }
        assertEquals(listOf("Ld3;.<init>()V"), calls)
        assertEquals(setOf(Skipped("d3", "()V", "java/lang/Object")), added)
    }

    @Test
    fun a_moved_new_object_is_still_recognised() {
        val (calls, _) = run { c ->
            c.visitTypeStmt(Op.NEW_INSTANCE, 1, 0, "Ld3;")
            c.visitStmt2R(Op.MOVE_OBJECT, 0, 1)
            c.visitMethodStmt(Op.INVOKE_DIRECT, intArrayOf(0, 2), Method("Lb;", "<init>", arrayOf("I"), "V"))
        }
        assertEquals(listOf("Ld3;.<init>(I)V"), calls)
    }

    @Test
    fun calls_to_a_class_own_constructor_and_to_super_are_left_alone() {
        val (calls, added) = run { c ->
            c.visitMethodStmt(Op.INVOKE_DIRECT, intArrayOf(5), Method("Ljava/lang/Object;", "<init>", arrayOf(), "V"))
            c.visitTypeStmt(Op.NEW_INSTANCE, 0, 0, "Lc2;")
            c.visitMethodStmt(Op.INVOKE_DIRECT, intArrayOf(0, 1), Method("Lc2;", "<init>", arrayOf("B"), "V"))
        }
        assertEquals(listOf("Ljava/lang/Object;.<init>()V", "Lc2;.<init>(B)V"), calls)
        assertTrue(added.isEmpty())
    }

    @Test
    fun a_skipped_constructor_is_added_back_and_runs() {
        // A class like R8 leaves it: a subclass of ArrayList with no constructor of its own.
        val w = ClassWriter(0)
        w.visit(Opcodes.V1_8, Opcodes.ACC_PUBLIC, "d3", null, "java/util/ArrayList", null)
        w.visitEnd()
        val skipped = SkippedConstructors()
        skipped.added.add(Skipped("d3", "(I)V", "java/util/ArrayList"))
        val fixed = finish(w.toByteArray(), skipped) { false }

        var version = 0
        ClassReader(fixed).accept(object : org.objectweb.asm.ClassVisitor(Opcodes.ASM9) {
            override fun visit(v: Int, a: Int, n: String?, s: String?, sup: String?, i: Array<out String>?) { version = v }
        }, 0)
        assertEquals(Opcodes.V1_5, version)

        val loader = object : ClassLoader(javaClass.classLoader) {
            fun define(): Class<*> = defineClass("d3", fixed, 0, fixed.size)
        }
        val made = loader.define().getConstructor(Int::class.javaPrimitiveType).newInstance(16)
        assertTrue(made is java.util.ArrayList<*>)
    }

    /** A class whose one method makes [call] as a plain (class) method call. */
    private fun calling(opcode: Int, owner: String): ByteArray {
        val w = ClassWriter(0)
        w.visit(Opcodes.V1_8, Opcodes.ACC_PUBLIC, "k", null, "java/lang/Object", null)
        val m = w.visitMethod(Opcodes.ACC_PUBLIC or Opcodes.ACC_STATIC, "go", "(Ljava/lang/Object;)V", null, null)
        m.visitCode()
        m.visitVarInsn(Opcodes.ALOAD, 0)
        if (opcode == Opcodes.INVOKESTATIC) {
            m.visitInsn(Opcodes.ACONST_NULL)
            m.visitInsn(Opcodes.ICONST_1)
            m.visitInsn(Opcodes.ACONST_NULL)
            m.visitMethodInsn(opcode, owner, "cancel\$default", "(L$owner;Ljava/util/concurrent/CancellationException;ILjava/lang/Object;)V", false)
        } else {
            m.visitMethodInsn(opcode, owner, "helper", "()V", false)
        }
        m.visitInsn(Opcodes.RETURN)
        m.visitMaxs(4, 1)
        m.visitEnd()
        w.visitEnd()
        return w.toByteArray()
    }

    /** Whether each method call in [bytes] is marked as a call on an interface. */
    private fun interfaceFlags(bytes: ByteArray): List<Boolean> {
        val flags = mutableListOf<Boolean>()
        ClassReader(bytes).accept(object : org.objectweb.asm.ClassVisitor(Opcodes.ASM9) {
            override fun visitMethod(a: Int, n: String?, d: String?, s: String?, e: Array<out String>?) = object : org.objectweb.asm.MethodVisitor(Opcodes.ASM9) {
                override fun visitMethodInsn(op: Int, owner: String?, name: String?, desc: String?, itf: Boolean) { flags += itf }
            }
        }, 0)
        return flags
    }

    @Test
    fun a_static_call_on_a_library_interface_is_marked_as_one() {
        // Android accepts a plain call here; the JVM wants it marked (kotlinx Job.cancel$default).
        val fixed = finish(calling(Opcodes.INVOKESTATIC, "kotlinx/coroutines/Job"), SkippedConstructors()) { false }
        assertEquals(listOf(true), interfaceFlags(fixed))
    }

    @Test
    fun a_call_on_an_interface_of_the_extension_itself_is_marked_as_one() {
        val fixed = finish(calling(Opcodes.INVOKESPECIAL, "q"), SkippedConstructors()) { it == "q" }
        assertEquals(listOf(true), interfaceFlags(fixed))
    }

    @Test
    fun static_calls_on_classes_stay_class_calls() {
        val fixed = finish(calling(Opcodes.INVOKESTATIC, "java/util/Collections"), SkippedConstructors()) { false }
        assertEquals(listOf(false), interfaceFlags(fixed))
    }

    @Test
    fun an_extension_building_a_network_client_builds_it_through_the_helper() {
        val w = ClassWriter(0)
        w.visit(Opcodes.V1_8, Opcodes.ACC_PUBLIC, "k", null, "java/lang/Object", null)
        val m = w.visitMethod(Opcodes.ACC_PUBLIC or Opcodes.ACC_STATIC, "go", "(Lokhttp3/OkHttpClient\$Builder;)Lokhttp3/OkHttpClient;", null, null)
        m.visitCode()
        m.visitVarInsn(Opcodes.ALOAD, 0)
        m.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "okhttp3/OkHttpClient\$Builder", "build", "()Lokhttp3/OkHttpClient;", false)
        m.visitInsn(Opcodes.ARETURN)
        m.visitMaxs(1, 1)
        m.visitEnd()
        w.visitEnd()
        val calls = mutableListOf<String>()
        ClassReader(finish(w.toByteArray(), SkippedConstructors()) { false }).accept(object : org.objectweb.asm.ClassVisitor(Opcodes.ASM9) {
            override fun visitMethod(a: Int, n: String?, d: String?, s: String?, e: Array<out String>?) = object : org.objectweb.asm.MethodVisitor(Opcodes.ASM9) {
                override fun visitMethodInsn(op: Int, owner: String, name: String, desc: String, itf: Boolean) { calls += "$op $owner.$name$desc" }
            }
        }, 0)
        assertEquals(listOf("${Opcodes.INVOKESTATIC} holo/Net.build(Lokhttp3/OkHttpClient\$Builder;)Lokhttp3/OkHttpClient;"), calls)
    }
}
