# Firebase Cloud Messaging for dil_app(... PUSH).
#
# Firebase ships as AARs on Google's Maven repository, built for Gradle; DIL
# builds without Gradle. So this does the part of Gradle an app with PUSH needs,
# once, at configure time:
#
#   - fetches exactly the artifacts pinned in dil/push/fcm_artifacts.txt (a
#     Java-only tree: firebase-messaging 23.2.1, the newest whose code is not
#     Kotlin; tools/notify-work/resolve-fcm.ps1 made the list), into
#     DIL_FCM_DIR (dil/third_party/fcm by default), checking each against the
#     SHA-256 pinned beside it when there is one;
#   - unpacks each AAR: its classes.jar (and libs/*.jar) go to d8 with DIL's own
#     Java, its AndroidManifest.xml to build.ps1's manifest merge, its res/ to
#     build.ps1's aapt2 (compiled, linked with --extra-packages, and the R
#     classes dexed -- library code reads its own strings through R);
#   - writes DilFcmConfig.java from the app's google-services.json, which
#     DilFcmInit hands to FirebaseApp.initializeApp().
#
# Nothing here runs for an app without PUSH: dil_app() includes this file only
# then.

get_filename_component(_dil_fcm_default "${CMAKE_CURRENT_LIST_DIR}/../third_party/fcm" ABSOLUTE)
set(DIL_FCM_DIR "${_dil_fcm_default}" CACHE PATH
    "Where dil::push's Firebase artifacts are kept (fetched into it if absent)")

set(DIL_FCM_ARTIFACTS "${CMAKE_CURRENT_LIST_DIR}/fcm_artifacts.txt")

# dil_fcm_fetch(<jars_var> <manifests_var> <res_var>)
#   jars_var       every jar d8 takes
#   manifests_var  every AAR's AndroidManifest.xml
#   res_var        "<package>\t<res dir>" for every AAR with resources
function(dil_fcm_fetch jars_var manifests_var res_var)
    # One fetch at a time (configures at once); one that waited finds the .done stamps.
    file(MAKE_DIRECTORY "${DIL_FCM_DIR}")
    file(LOCK "${DIL_FCM_DIR}/fetch.lock" GUARD FUNCTION TIMEOUT 3600)
    file(STRINGS "${DIL_FCM_ARTIFACTS}" _lines REGEX "^[^#]")
    set(_jars "")
    set(_manifests "")
    set(_res "")
    foreach(_line IN LISTS _lines)
        string(STRIP "${_line}" _line)
        if(NOT _line)
            continue()
        endif()
        string(REPLACE ":" ";" _p "${_line}")
        list(LENGTH _p _n)
        list(GET _p 0 _g)
        list(GET _p 1 _a)
        list(GET _p 2 _v)
        list(GET _p 3 _pack)
        set(_sha "")
        if(_n GREATER 4)
            list(GET _p 4 _sha)
        endif()

        set(_dir "${DIL_FCM_DIR}/${_g}_${_a}_${_v}")
        set(_file "${_dir}/${_a}-${_v}.${_pack}")
        if(NOT EXISTS "${_dir}/.done")
            file(MAKE_DIRECTORY "${_dir}")
            string(REPLACE "." "/" _gpath "${_g}")
            set(_rel "${_gpath}/${_a}/${_v}/${_a}-${_v}.${_pack}")
            set(_got FALSE)
            foreach(_repo "https://dl.google.com/dl/android/maven2" "https://repo1.maven.org/maven2")
                file(DOWNLOAD "${_repo}/${_rel}" "${_file}" STATUS _st TLS_VERIFY ON)
                list(GET _st 0 _code)
                if(_code EQUAL 0)
                    set(_got TRUE)
                    break()
                endif()
            endforeach()
            if(NOT _got)
                file(REMOVE "${_file}")
                message(FATAL_ERROR "DIL PUSH: could not fetch ${_g}:${_a}:${_v} (${_pack})")
            endif()
            if(_sha)
                file(SHA256 "${_file}" _have)
                if(NOT _have STREQUAL _sha)
                    file(REMOVE "${_file}")
                    message(FATAL_ERROR "DIL PUSH: ${_a}-${_v}.${_pack} does not match its pinned SHA-256")
                endif()
            endif()
            if(_pack STREQUAL "aar")
                file(ARCHIVE_EXTRACT INPUT "${_file}" DESTINATION "${_dir}/x")
            endif()
            file(WRITE "${_dir}/.done" "${_line}\n")
            message(STATUS "DIL PUSH: fetched ${_g}:${_a}:${_v}")
        endif()

        if(_pack STREQUAL "aar")
            if(EXISTS "${_dir}/x/classes.jar")
                list(APPEND _jars "${_dir}/x/classes.jar")
            endif()
            file(GLOB _libjars "${_dir}/x/libs/*.jar")
            list(APPEND _jars ${_libjars})
            if(EXISTS "${_dir}/x/AndroidManifest.xml")
                list(APPEND _manifests "${_dir}/x/AndroidManifest.xml")
                file(GLOB_RECURSE _resfiles "${_dir}/x/res/*")
                if(_resfiles)
                    file(READ "${_dir}/x/AndroidManifest.xml" _mx)
                    if(_mx MATCHES "package=\"([^\"]+)\"")
                        list(APPEND _res "${CMAKE_MATCH_1}\t${_dir}/x/res")
                    endif()
                endif()
            endif()
        else()
            list(APPEND _jars "${_file}")
        endif()
    endforeach()
    set(${jars_var} "${_jars}" PARENT_SCOPE)
    set(${manifests_var} "${_manifests}" PARENT_SCOPE)
    set(${res_var} "${_res}" PARENT_SCOPE)
endfunction()

# dil_fcm_config(<google-services.json> <package> <out .java>)
#
# The one client in the JSON whose package is <package> (the app's manifest's),
# or the first when none matches, as Java constants.
function(dil_fcm_config json package out_java)
    if(NOT EXISTS "${json}")
        message(FATAL_ERROR "dil_app(): PUSH_CONFIG ${json} does not exist")
    endif()
    file(READ "${json}" _j)
    string(JSON _number GET "${_j}" project_info project_number)
    string(JSON _project GET "${_j}" project_info project_id)
    string(JSON _bucket ERROR_VARIABLE _no_bucket GET "${_j}" project_info storage_bucket)
    if(_no_bucket)
        set(_bucket "")
    endif()
    string(JSON _nclients LENGTH "${_j}" client)
    set(_pick 0)
    math(EXPR _last "${_nclients} - 1")
    foreach(_i RANGE ${_last})
        string(JSON _pkg ERROR_VARIABLE _e GET "${_j}" client ${_i} client_info android_client_info package_name)
        if(NOT _e AND _pkg STREQUAL package)
            set(_pick ${_i})
            break()
        endif()
    endforeach()
    string(JSON _app_id GET "${_j}" client ${_pick} client_info mobilesdk_app_id)
    string(JSON _api_key GET "${_j}" client ${_pick} api_key 0 current_key)
    string(JSON _pkg ERROR_VARIABLE _e GET "${_j}" client ${_pick} client_info android_client_info package_name)
    if(package AND NOT _pkg STREQUAL package)
        message(WARNING "dil_app(): ${json} has no client for package ${package}; using ${_pkg}'s. "
                        "FCM will refuse to register until the Firebase project has an Android app "
                        "for ${package}.")
    endif()
    file(WRITE "${out_java}.tmp"
"// Generated by dil/push/dil_fcm.cmake from ${json}. Do not edit.
package dil;

final class DilFcmConfig {
    static final String APP_ID = \"${_app_id}\";
    static final String API_KEY = \"${_api_key}\";
    static final String PROJECT_ID = \"${_project}\";
    static final String SENDER_ID = \"${_number}\";
    static final String STORAGE_BUCKET = \"${_bucket}\";

    private DilFcmConfig() {}
}
")
    configure_file("${out_java}.tmp" "${out_java}" COPYONLY)
endfunction()
