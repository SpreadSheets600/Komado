package com.mediumdev.scancore.host.desktop

/*
 * Copyright (C) Contributors to the Suwayomi project
 *
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassVisitor
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.FieldVisitor
import org.objectweb.asm.Handle
import org.objectweb.asm.MethodVisitor
import org.objectweb.asm.Opcodes
import java.nio.file.FileSystems
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardOpenOption
import kotlin.streams.asSequence

object BytecodeEditor {
    private val logger =
        object {
            fun trace(message: () -> Any?) = Unit

            fun error(
                e: Throwable,
                message: () -> Any?,
            ) = System.err.println("${message()}: $e")
        }

    fun fixAndroidClasses(
        jarFile: Path,
        runtime: ClassLoader? = null,
    ) {
        pluginClasses.set(runtime)
        try {
            fix(jarFile)
        } finally {
            pluginClasses.remove()
        }
    }

    private fun fix(jarFile: Path) {
        FileSystems.newFileSystem(jarFile, null as ClassLoader?)?.use {
            val interfaces = HashSet<String>()
            Files
                .walk(it.getPath("/"))
                .asSequence()
                .filter { p -> p.toString().endsWith(".class") }
                .forEach { p ->
                    runCatching {
                        val reader = ClassReader(Files.readAllBytes(p))
                        if (reader.access and Opcodes.ACC_INTERFACE != 0) interfaces.add(reader.className)
                    }
                }
            Files
                .walk(it.getPath("/"))
                .asSequence()
                .filterNotNull()
                .filterNot(Files::isDirectory)
                .mapNotNull(::getClassBytes)
                .map { pair -> transform(pair, interfaces) }
                .forEach(::write)
        }
    }

    private fun getClassBytes(path: Path): Pair<Path, ByteArray>? {
        return try {
            if (path.toString().endsWith(".class")) {
                val bytes = Files.readAllBytes(path)
                if (bytes.size < 4) {
                    return null
                }
                val cafebabe =
                    String.format(
                        "%02X%02X%02X%02X",
                        bytes[0],
                        bytes[1],
                        bytes[2],
                        bytes[3],
                    )
                if (cafebabe.lowercase() != "cafebabe") {
                    return null
                }

                path to bytes
            } else {
                null
            }
        } catch (e: Exception) {
            logger.error(e) { "Error loading class from Path: $path" }
            null
        }
    }

    private const val REPLACEMENT_PATH = "xyz/nulldev/androidcompat/replace"

    private val hostInterfaces = java.util.concurrent.ConcurrentHashMap<String, Boolean>()

    private val pluginClasses = ThreadLocal<ClassLoader?>()

    private fun isInterface(
        owner: String?,
        jarInterfaces: Set<String>,
    ): Boolean {
        if (owner == null || owner.startsWith("[")) return false
        if (owner in jarInterfaces) return true
        pluginClasses.get()?.let { loader ->
            runCatching { Class.forName(owner.replace('/', '.'), false, loader).isInterface }.getOrNull()?.let { return it }
        }
        return hostInterfaces.getOrPut(owner) {
            runCatching { Class.forName(owner.replace('/', '.'), false, BytecodeEditor::class.java.classLoader).isInterface }.getOrDefault(false)
        }
    }

    private val classesToReplace =
        listOf(
            "java/text/SimpleDateFormat",
        )

    private fun String?.replaceDirectly() =
        when (this) {
            null -> null
            in classesToReplace -> "$REPLACEMENT_PATH/$this"
            else -> this
        }

    private fun String?.replaceIndirectly(): String? {
        if (this == null) return null
        var classReference: String = this
        classesToReplace.forEach {
            classReference = classReference.replace(it, "$REPLACEMENT_PATH/$it")
        }
        return classReference
    }

    private fun transform(
        pair: Pair<Path, ByteArray>,
        jarInterfaces: Set<String>,
    ): Pair<Path, ByteArray> {
        val cr = ClassReader(pair.second)
        val cw = ClassWriter(cr, 0)
        cr.accept(
            object : ClassVisitor(Opcodes.ASM5, cw) {
                override fun visitField(
                    access: Int,
                    name: String?,
                    desc: String?,
                    signature: String?,
                    cst: Any?,
                ): FieldVisitor? {
                    logger.trace { "CLass Field" to "${desc.replaceIndirectly()}: ${cst?.let { it::class.java.simpleName }}: $cst" }
                    return super.visitField(access, name, desc.replaceIndirectly(), signature, cst)
                }

                override fun visit(
                    version: Int,
                    access: Int,
                    name: String?,
                    signature: String?,
                    superName: String?,
                    interfaces: Array<out String>?,
                ) {
                    logger.trace { "Visiting $name: $signature: $superName" }
                    super.visit(version, access, name, signature, superName, interfaces)
                }

                override fun visitMethod(
                    access: Int,
                    name: String,
                    desc: String,
                    signature: String?,
                    exceptions: Array<String?>?,
                ): MethodVisitor {
                    logger.trace { "Processing method $name: ${desc.replaceIndirectly()}: $signature" }
                    val mv: MethodVisitor? =
                        super.visitMethod(
                            access,
                            name,
                            desc.replaceIndirectly(),
                            signature,
                            exceptions,
                        )
                    return object : MethodVisitor(Opcodes.ASM5, mv) {
                        override fun visitLdcInsn(cst: Any?) {
                            logger.trace { "Ldc" to "${cst?.let { "${it::class.java.simpleName}: $it" }}" }
                            super.visitLdcInsn(cst)
                        }

                        override fun visitTypeInsn(
                            opcode: Int,
                            type: String?,
                        ) {
                            logger.trace {
                                "Type" to "$opcode: ${type.replaceDirectly()}"
                            }
                            super.visitTypeInsn(
                                opcode,
                                type.replaceDirectly(),
                            )
                        }

                        override fun visitMethodInsn(
                            opcode: Int,
                            owner: String?,
                            name: String?,
                            desc: String?,
                            itf: Boolean,
                        ) {
                            logger.trace {
                                "Method" to "$opcode: ${owner.replaceDirectly()}: $name: ${desc.replaceIndirectly()}"
                            }
                            val onInterface = itf || isInterface(owner, jarInterfaces)
                            super.visitMethodInsn(
                                if (onInterface && opcode == Opcodes.INVOKEVIRTUAL) Opcodes.INVOKEINTERFACE else opcode,
                                owner.replaceDirectly(),
                                name,
                                desc.replaceIndirectly(),
                                onInterface,
                            )
                        }

                        override fun visitFieldInsn(
                            opcode: Int,
                            owner: String?,
                            name: String?,
                            desc: String?,
                        ) {
                            logger.trace { "Field" to "$opcode: $owner: $name: ${desc.replaceIndirectly()}" }
                            super.visitFieldInsn(opcode, owner, name, desc.replaceIndirectly())
                        }

                        override fun visitFrame(
                            type: Int,
                            numLocal: Int,
                            local: Array<out Any?>?,
                            numStack: Int,
                            stack: Array<out Any?>?,
                        ) {
                            fun replaced(items: Array<out Any?>?) = items?.map { if (it is String) it.replaceDirectly() else it }?.toTypedArray()
                            super.visitFrame(type, numLocal, replaced(local), numStack, replaced(stack))
                        }

                        override fun visitInvokeDynamicInsn(
                            name: String?,
                            desc: String?,
                            bsm: Handle?,
                            vararg bsmArgs: Any?,
                        ) {
                            logger.trace { "InvokeDynamic" to "$name: $desc" }
                            super.visitInvokeDynamicInsn(name, desc, bsm, *bsmArgs)
                        }
                    }
                }
            },
            0,
        )
        return pair.first to cw.toByteArray()
    }

    private fun write(pair: Pair<Path, ByteArray>) {
        Files.write(
            pair.first,
            pair.second,
            StandardOpenOption.CREATE,
            StandardOpenOption.TRUNCATE_EXISTING,
        )
    }
}
