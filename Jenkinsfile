// arcana-desktop-rust CI: the three desktop platforms in parallel; the build fails if any fails.
//  * Linux  (bluesea, Docker): `bash scripts/ci-check.sh` in Dockerfile.ci --target ci, then a GUI
//    smoke test (.deb installed + started under Xvfb + headless Weston, .AppImage started; Dockerfile.ci --target gui), then Sonar.
//    Only this branch takes lock('ci-heavy-build'): it shares bluesea's memory with the other
//    Rust repos (2026-09-24 overnight hang). The Windows / Mac agents are separate machines.
//  * Windows (label `windows`, office MSI laptop): scripts/ci-windows.ps1 — cargo test + release.
//  * macOS  (label `macos`, Mac mini): scripts/ci-native.sh — cargo test + release.
// Both native scripts install rustup for the build user if cargo is missing (idempotent).
// Timeouts: there is deliberately NO pipeline-level timeout. It counted from build start, so time
// spent waiting for lock('ci-heavy-build') (shared with arcana-cloud-rust and other Rust builds)
// burned the budget: 120 min ABORTED twice on 2026-10-30, and 240 min still ABORTED PR-53/54/55 on
// 2026-11-25 before the Linux branch ran a single step. Each branch now has its own timeout, and
// on Linux `lock` comes BEFORE `timeout` — stage options nest in declaration order, so the clock
// starts only after the lock is acquired (same rule as arcana-cloud-rust's Jenkinsfile). The limits
// of Windows and macOS do count the wait for their agent: it can be offline, and then only the limit
// ends the build. They hold no lock.
pipeline {
    agent none
    options {
        buildDiscarder(logRotator(numToKeepStr: '20'))
        // PR builds: a newer push aborts the older build (frees executors + locks; Renovate PR-75 stacked #4-#8 2026-12-09).
        // main / release branches: abortPrevious=false -> queue, never cut a release/sign/push midway.
        disableConcurrentBuilds(abortPrevious: env.CHANGE_ID != null)
    }
    stages {
        stage('Platforms') {
            parallel {
                stage('Linux') {
                    agent { label 'built-in' }
                    // lock BEFORE timeout: lock-wait must not count. 12 h is only a backstop for what
                    // the limit of the stage 'Build' does not cover: the wait for an executor (this
                    // branch holds the lock meanwhile), the checkout and `post`.
                    options {
                        // main goes before every PR of all repos that share this lock; equal priority: first come, first served
                        lock(resource: 'ci-heavy-build', priority: env.BRANCH_NAME == 'main' ? 2 : 0)
                        timeout(time: 12, unit: 'HOURS')
                    }
                    environment {
                        // Branch + build number: build numbers restart per branch, so "build-14" alone let
                        // PR-17 #14 and main #14 share (and delete) one image/container name.
                        CI_ID = "${env.BRANCH_NAME.toLowerCase().replaceAll('[^a-z0-9_.-]', '-')}-${env.BUILD_NUMBER}"
                        IMG = "arcana-desktop-rust-ci:${CI_ID}"
                        GUI_IMG = "arcana-desktop-rust-gui:${CI_ID}"
                        // The CI host also runs other services and has 23 GB. Four compiler jobs with full debug
                        // info took 6.6 GB here. Over the limit this container fails, not the host.
                        LIMITS = '--memory 6g --memory-swap 6g -e CARGO_BUILD_JOBS=2 -e CARGO_INCREMENTAL=0 -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0'
                    }
                    stages {
                    // The time limit is on this inner stage because a stage applies its options before it gets its
                    // agent: next to `agent`, or in the options at the top, it also counts the wait for a free
                    // executor. On 2026-12-28 a build spent two of its three hours waiting like that.
                    stage('Build') {
                    options { timeout(time: 150, unit: 'MINUTES') }
                    stages {
                        stage('Check') {
                            steps {
                                sh '''
                                    set -e
                                    docker build -f Dockerfile.ci --target ci -t "$IMG" .
                                    C="desktop-ci-$CI_ID"
                                    trap 'docker rm -fv "$C" >/dev/null 2>&1 || true' EXIT
                                    trap 'exit 143' TERM INT HUP
                                    docker rm -fv "$C" >/dev/null 2>&1 || true
                                    set +e; docker run $LIMITS --name "$C" "$IMG"; RC=$?; set -e
                                    docker cp "$C":/app/clippy-report.json . 2>/dev/null || true
                                    docker cp "$C":/app/lcov.info . 2>/dev/null || true
                                    docker rm -fv "$C" >/dev/null
                                    exit $RC
                                '''
                            }
                        }
                        stage('GUI smoke (X11 + Wayland)') {
                            steps {
                                sh '''
                                    set -e
                                    docker build -f Dockerfile.ci --target gui -t "$GUI_IMG" .
                                    C="desktop-gui-$CI_ID"
                                    trap 'docker rm -fv "$C" >/dev/null 2>&1 || true' EXIT
                                    trap 'exit 143' TERM INT HUP
                                    docker rm -fv "$C" >/dev/null 2>&1 || true
                                    rm -rf smoke-out
                                    set +e; docker run $LIMITS --name "$C" "$GUI_IMG"; RC=$?; set -e
                                    docker cp "$C":/app/smoke-out ./smoke-out 2>/dev/null || true
                                    docker rm -fv "$C" >/dev/null
                                    exit $RC
                                '''
                            }
                            post { always { archiveArtifacts artifacts: 'smoke-out/*.png', allowEmptyArchive: true } }
                        }
        stage('SonarQube Analysis') {
                            steps {
                                withSonarQubeEnv('SonarQube') {
                                    sh '''
                                        set -e
                                        sonar-scanner \
                                          -Dsonar.projectKey=desktop-rust-app \
                                          -Dsonar.projectName="Desktop Rust App" \
                                          -Dsonar.projectVersion="$(git rev-parse --short HEAD)" \
                                          -Dsonar.sources=crates,plugins,xtask \
                                          -Dsonar.exclusions=**/target/** \
                                          -Dsonar.scm.disabled=true \
                                          -Dsonar.rust.clippy.enabled=false \
                                          -Dsonar.rust.clippyReport.reportPaths=clippy-report.json \
                                          -Dsonar.rust.lcov.reportPaths=lcov.info
                                        # Not in the log, and to curl through stdin: arguments are visible to other processes.
                                        set +x
                                        TOKEN="${SONAR_AUTH_TOKEN:-$SONAR_TOKEN}"
                                        RT=.scannerwork/report-task.txt
                                        [ -f "$RT" ] || { echo "report-task.txt not found"; exit 1; }
                                        CE=$(grep '^ceTaskId=' "$RT" | cut -d= -f2-)
                                        AID=""
                                        for i in $(seq 1 60); do
                                            R=$(printf 'user = "%s:"\\n' "$TOKEN" | curl -s -K - "$SONAR_HOST_URL/api/ce/task?id=$CE")
                                            ST=$(echo "$R" | grep -o '"status":"[A-Z_]*"' | head -1 | cut -d'"' -f4)
                                            if [ "$ST" = "SUCCESS" ]; then AID=$(echo "$R" | grep -o '"analysisId":"[^"]*"' | head -1 | cut -d'"' -f4); break; fi
                                            if [ "$ST" = "FAILED" ] || [ "$ST" = "CANCELED" ]; then echo "CE task $ST"; exit 1; fi
                                            sleep 5
                                        done
                                        [ -n "$AID" ] || { echo "CE task did not finish"; exit 1; }
                                        G=$(printf 'user = "%s:"\\n' "$TOKEN" | curl -s -K - "$SONAR_HOST_URL/api/qualitygates/project_status?analysisId=$AID")
                                        GST=$(echo "$G" | grep -o '"status":"[A-Z]*"' | head -1 | cut -d'"' -f4)
                                        echo "Quality gate: ${GST:-UNKNOWN}"
                                        [ "$GST" = "OK" ] || { echo "$G"; exit 1; }
                                    '''
                                }
                            }
                        }
                        stage("Safe Qube") {
                            // safe-qube (jrjohn/arcana-safe-qube): secrets, dependency CVEs, container/IaC config and
                            // Arcana rules. BLOCKING MODE (P3): critical = build fails; below threshold only = UNSTABLE;
                            // the report is archived either way. Same DinD-safe shape as Architecture Qube below.
                            steps {
                                withCredentials([usernamePassword(credentialsId: 'github-credentials', usernameVariable: 'SQ_GH_USER', passwordVariable: 'GITHUB_TOKEN')]) {
                                script {
                                    def sqRc = sh(returnStatus: true, script: """
                                        SQ="arcana-safe-qube-\$(printf '%s' "\${BRANCH_NAME}-\${BUILD_NUMBER}" | tr -c 'A-Za-z0-9_.-' '-')"
                                        trap 'docker rm -fv "\$SQ" >/dev/null 2>&1 || true' EXIT
                                        # sh skips the EXIT trap when Jenkins stops the step (abort, timeout): make TERM a normal exit
                                        trap 'exit 143' TERM INT HUP
                                        docker rm -fv "\$SQ" 2>/dev/null || true
                                        # Pinned in tools/safe-qube.version; NO :latest fallback (an unpinned image would
                                        # change the verdict without a commit here).
                                        SQ_IMG="arcana.boo/arcana/safe-qube:\$(tr -d '[:space:]' < tools/safe-qube.version)"
                                        docker image inspect "\$SQ_IMG" >/dev/null 2>&1 || docker pull -q "\$SQ_IMG" >/dev/null \\
                                            || { echo "\$SQ_IMG not pullable — NOT a pass"; exit 1; }
                                        docker create --name "\$SQ" -v /src -v /output "\$SQ_IMG" \\
                                            scan /src --framework desktop-rust --ci --format json,markdown,sarif,pr-comment -o /output >/dev/null
                                        tar --exclude=./.git --exclude=./target --exclude=./node_modules --exclude=./build \\
                                            --exclude=./.gradle --exclude=./coverage --exclude=./.scannerwork \\
                                            --exclude=./arch-qube-reports --exclude=./safe-qube-reports \\
                                            -C . -cf - . | docker cp - "\$SQ":/src
                                        set +e
                                        docker start -a "\$SQ"
                                        SQ_RC=\$?
                                        set -e
                                        mkdir -p safe-qube-reports
                                        docker cp "\$SQ":/output/. safe-qube-reports/ 2>/dev/null || true
                                        # PR builds: one summary comment on the PR (edited on each build). Token via env NAME only.
                                        if [ -n "\${CHANGE_ID:-}" ]; then
                                            SQ_REPO=\$(printf '%s' "\${CHANGE_URL:-}" | sed -E 's#https://github.com/([^/]+/[^/]+)/pull/.*#\\1#')
                                            docker run --rm -e GITHUB_TOKEN --volumes-from "\$SQ" "\$SQ_IMG" \\
                                                pr-comment /output/safe-qube-pr-comment.md --repo "\$SQ_REPO" --pr "\$CHANGE_ID" || true
                                        fi
                                        exit \$SQ_RC
                                    """)
                                    archiveArtifacts artifacts: 'safe-qube-reports/**', allowEmptyArchive: true
                                    // BLOCKING (P3): a critical finding, or a scan that could not run, fails the build;
                                    // below threshold without a critical is a warning (UNSTABLE). Exit codes: safe-qube 0.6.0.
                                    if (sqRc == 3) {
                                        // stage-only warning: a build marked UNSTABLE is reported to GitHub as a FAILED check
                                        catchError(buildResult: 'SUCCESS', stageResult: 'UNSTABLE') {
                                            error('safe-qube: below threshold (no critical) — see safe-qube-reports')
                                        }
                                    } else if (sqRc != 0) {
                                        error("safe-qube: critical finding or scan failure (exit ${sqRc}) — see safe-qube-reports")
                                    }
                                }
                                }
                            }
                        }

                        stage('Architecture Qube') {
                            // Blocking, threshold 90 — same recipe as arcana-cloud-rust: copy the source IN via a
                            // tar stream (a -v bind of $WORKSPACE would resolve on the host and scan an empty
                            // tree) and the report OUT with docker cp. `rust-desktop` (arch-qube >= 0.5.0) classifies the
                            // view / view-model / plugin layers too; the backend `rust` profile left arcana-ui
                            // unclassified, so its UI rules passed vacuously.
                            environment { AQ_FRAMEWORK = 'rust-desktop' }
                            steps {
                                sh '''
                                    set +e
                                    # Pinned version, same file and image order as tools/arch-check.sh. No
                                    # :latest fallback: an unpinned image changes the verdict on an
                                    # unrelated arch-qube release. Neither image → fail (NOT a pass).
                                    AQ_VER=$(tr -d '[:space:]' < tools/arch-qube.version)
                                    AQ_IMG=""
                                    for cand in "ghcr.io/jrjohn/arch-qube:${AQ_VER}" "arcana.boo/arcana/arch-qube:${AQ_VER}"; do
                                        if docker image inspect "$cand" >/dev/null 2>&1 || docker pull -q "$cand" >/dev/null 2>&1; then
                                            AQ_IMG="$cand"; break
                                        fi
                                    done
                                    [ -n "$AQ_IMG" ] || { echo "arch-qube ${AQ_VER} not pullable from ghcr.io or arcana.boo — NOT a pass"; exit 1; }
                                    echo "arch-qube image: $AQ_IMG"
                                    AQ="arcana-arch-qube-desktop-${CI_ID}"
                                    trap 'docker rm -fv "$AQ" >/dev/null 2>&1 || true' EXIT
                                    trap 'exit 143' TERM INT HUP
                                    docker rm -fv "$AQ" 2>/dev/null || true
                                    docker create --name "$AQ" --network devops_default -v /src -v /output \
                                        "$AQ_IMG" \
                                        scan /src --framework "$AQ_FRAMEWORK" --no-ai --ci \
                                        --format json,markdown -o /output --threshold 90 || exit 1
                                    tar --exclude=./.git --exclude=./target --exclude=./.scannerwork \
                                        --exclude=./arch-qube-reports -C . -cf - . | docker cp - "$AQ":/src || { docker rm -fv "$AQ"; exit 1; }
                                    # set +e above: under Jenkins' default `sh -e` a failing scan used to
                                    # abort here, skipping the report copy and leaking the container.
                                    docker start -a "$AQ"
                                    AQ_RC=$?
                                    mkdir -p arch-qube-reports
                                    docker cp "$AQ":/output/. arch-qube-reports/ 2>/dev/null || true
                                    docker rm -fv "$AQ" 2>/dev/null || true
                                    cat arch-qube-reports/arch-qube.md 2>/dev/null | head -40 || true
                                    exit $AQ_RC
                                '''
                            }
                            post { always { archiveArtifacts artifacts: 'arch-qube-reports/*', allowEmptyArchive: true } }
                        }
                    }
                    }
                    }
                    // always = also on abort/failure. The in-step `docker rm -f` never runs when a build is
                    // stopped mid-step, which leaked 4 containers (~48 GB) and filled /data on 2026-10-19.
                    post { always { sh 'docker rm -f "desktop-ci-$CI_ID" "desktop-gui-$CI_ID" >/dev/null 2>&1 || true; docker rmi "$IMG" "$GUI_IMG" >/dev/null 2>&1 || true' } }
                }
                stage('Windows') {
                    agent { label 'windows' }
                    options { timeout(time: 90, unit: 'MINUTES') }
                    steps {
                        bat 'powershell -NoProfile -ExecutionPolicy Bypass -File scripts\\ci-windows.ps1'
                    }
                }
                stage('macOS') {
                    agent { label 'macos' }
                    options { timeout(time: 90, unit: 'MINUTES') }
                    steps {
                        sh 'bash scripts/ci-native.sh'
                    }
                    post { success { archiveArtifacts artifacts: 'dist/*.dmg', allowEmptyArchive: true } }
                }
            }
        }
    }
}
