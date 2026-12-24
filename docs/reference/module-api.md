<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# What a host calls on a module

WittyMediaServer Module API 7.0.0. The full types are in the Rust crate `witty-api`.

## ready

`GET /.well-known/witty/ready`

Answer once the process can take calls.

Answers 200: `Health`.

## health

`GET /.well-known/witty/health`

How the process is doing.

Answers 200: `Health`.

## lifecycleInstall

`POST /v1/lifecycle/install`

The module was installed. An error rolls the install back.

Takes `Install`. Answers 204: nothing.

## lifecycleUpgrade

`POST /v1/lifecycle/upgrade`

A new version is taking over.

Takes `Upgrade`. Answers 204: nothing.

## lifecycleMigrate

`POST /v1/lifecycle/migrate`

Move the data folder from one format to another. A snapshot is restored if this fails.

Takes `Migrate`. Answers 204: nothing.

## lifecycleEnable

`POST /v1/lifecycle/enable`

The module was turned on.

Answers 204: nothing.

## lifecycleDisable

`POST /v1/lifecycle/disable`

The module is being turned off.

Answers 204: nothing.

## lifecycleQuiesce

`POST /v1/lifecycle/quiesce`

Finish writes and take no new ones until the process stops.

Answers 204: nothing.

## lifecycleBackup

`POST /v1/lifecycle/backup`

A backup is about to copy the data folder: flush, and say what else to keep.

Answers 200: `BackupPrepared`.

## lifecycleBackedUp

`POST /v1/lifecycle/backed-up`

The backup is over: write again.

Takes `BackedUp`. Answers 204: nothing.

## lifecycleRestoring

`POST /v1/lifecycle/restoring`

The data folder is about to be replaced from a backup: let go of its files.

Answers 204: nothing.

## lifecycleRestore

`POST /v1/lifecycle/restore`

The data folder was restored from a backup.

Answers 204: nothing.

## lifecycleUninstall

`POST /v1/lifecycle/uninstall`

The module is being removed.

Takes `Uninstall`. Answers 204: nothing.

## lifecycleExport

`POST /v1/lifecycle/export`

Stream the module's data as a zip.

Answers 200: a stream of bytes.

## setLogTopics

`PUT /v1/log/topics`

An administrator turned log topics on or off.

Takes `LogTopics`. Answers 204: nothing.

## runJob

`POST /v1/jobs/{id}`

Run one of the module's declared jobs.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `JobRun`. Answers 200: `JobResult`.

## runCheck

`POST /v1/checks/{check}`

Run one of the module's declared checks.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `check` | path | yes |  |

Answers 200: `CheckResult`.

## diagnose

`POST /v1/diagnose`

Start diagnosing a folder or file an administrator picked, as one of the kinds the manifest's extends.diagnose lists.

Takes `DiagnoseRequest`. Answers 202: nothing.

## scanIdentify

`POST /v1/scan/identify`

Say whether a file belongs to the module, and what it is.

Takes `Identify`. Answers 200: `Identified`.

## scanIdentifyBatch

`POST /v1/scan/identify-batch`

Say whether each file of a folder belongs to the module, and what it is, all at once.

Takes `IdentifyBatch`. Answers 200: `IdentifiedBatch`.

## scanDescribe

`POST /v1/scan/describe`

Describe an item the module claimed. Always after identify.

Takes `Describe`. Answers 200: `Described`.

## uiSource

`POST /v1/ui/sources/{source}`

Data for an SDUI source binding. source is its short name, without the module's: stations for wittyradio.stations.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `source` | path | yes |  |

Takes `SourceRequest`. Answers 200: `SourceAnswer`.

## uiCommand

`POST /v1/ui/commands/{command}`

Runs an app's page command the module owns.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `command` | path | yes | The module's own name for the command, without the `&lt;module>:` prefix. |

Takes `CommandRequest`. Answers 200: `CommandAnswer`.

## answerFeature

`POST /v1/features/{name}/{call}`

Answer a call to a shared feature this module provides.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `name` | path | yes |  |
| `call` | path | yes |  |

Takes `FeatureCall`. Answers 200: `FeatureAnswer`.

## deliverEvent

`POST /v1/events`

An event the module subscribes to. At least once: dedupe by id.

Takes `Event`. Answers 204: nothing.

## doctor

`GET /v1/doctor`

What the module finds when it looks at itself and its surroundings.

Answers 200: `DoctorAnswer`.

## playOpen

`POST /v1/play/open`

Say what the app's own player plays for an item or a key of the module.

Takes `PlayOpen`. Answers 200: `Playing`.
