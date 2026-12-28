#include <ntddk.h>
#include <wdf.h>
#include <ntstrsafe.h>
#ifdef USB_TAP
#include <usb.h>
#include <usbioctl.h>
#define TAP L"TraceUSB"
#else
#define TAP L"TraceSerial"
#endif

#define SLOT_COUNT 256
#define LIMIT 4096
typedef struct {
    LARGE_INTEGER time;
    ULONG sequence, original, count, incoming;
    UCHAR bytes[LIMIT];
} FRAME;
C_ASSERT(sizeof(FRAME)==4120);
typedef struct {
    KSPIN_LOCK lock;
    LONG active;
    ULONG head,used,seq;
    FRAME frames[SLOT_COUNT];
} STREAM;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(STREAM, Stream)
typedef struct { WDFDEVICE control; } FILTER;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(FILTER, Filter)
typedef struct {
    PVOID buffer;
    PMDL mdl;
    ULONG limit;
    BOOLEAN incoming;
#ifdef USB_TAP
    PURB urb;
#endif
} SAMPLE;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(SAMPLE, Sample)
static LONG serial;
DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_DEVICE_ADD Add;
EVT_WDF_DEVICE_FILE_CREATE Open;
EVT_WDF_FILE_CLEANUP Close;
EVT_WDF_IO_QUEUE_IO_READ Poll;
EVT_WDF_OBJECT_CONTEXT_CLEANUP Release;
EVT_WDF_REQUEST_COMPLETION_ROUTINE Done;
#ifdef USB_TAP
EVT_WDF_IO_QUEUE_IO_INTERNAL_DEVICE_CONTROL Usb;
#else
EVT_WDF_IO_QUEUE_IO_READ Read;
EVT_WDF_IO_QUEUE_IO_WRITE Write;
#endif

void Open(WDFDEVICE d,WDFREQUEST r,WDFFILEOBJECT f){
    STREAM *s=Stream(d); KIRQL k;
    UNREFERENCED_PARAMETER(f);
    KeAcquireSpinLock(&s->lock,&k);
    s->used=s->head=s->seq=0;
    InterlockedExchange(&s->active,1);
    KeReleaseSpinLock(&s->lock,k);
    WdfRequestComplete(r,STATUS_SUCCESS);
}
void Close(WDFFILEOBJECT f){
    STREAM *s=Stream(WdfFileObjectGetDevice(f));
    InterlockedExchange(&s->active,0);
}
void Poll(WDFQUEUE q,WDFREQUEST r,size_t len){
    STREAM *s=Stream(WdfIoQueueGetDevice(q));
    PVOID p; KIRQL k; size_t n=0;
    NTSTATUS st=WdfRequestRetrieveOutputBuffer(r,sizeof(FRAME),&p,NULL);
    if(NT_SUCCESS(st)){
        while(len-n>=sizeof(FRAME) && n<32*sizeof(FRAME)){
            KeAcquireSpinLock(&s->lock,&k);
            if(!s->used){ KeReleaseSpinLock(&s->lock,k); break; }
            RtlCopyMemory((PUCHAR)p+n,&s->frames[s->head],sizeof(FRAME));
            s->head=(s->head+1)%SLOT_COUNT; s->used--;
            KeReleaseSpinLock(&s->lock,k);
            n+=sizeof(FRAME);
        }
    }
    WdfRequestCompleteWithInformation(r,st,n);
}
static void Record(STREAM *s,SAMPLE *a,ULONG length){
    KIRQL k; FRAME *f; PVOID p=a->buffer;
    ULONG n=min(min(length,a->limit),LIMIT);
    if(!n || !s->active) return;
    if(a->mdl){
        n=min(n,MmGetMdlByteCount(a->mdl));
        p=MmGetSystemAddressForMdlSafe(a->mdl,NormalPagePriority|MdlMappingNoExecute);
    }
    if(!p || !n) return;
    KeAcquireSpinLock(&s->lock,&k);
    if(s->active){
        f=&s->frames[(s->head+s->used)%SLOT_COUNT];
        if(s->used==SLOT_COUNT) s->head=(s->head+1)%SLOT_COUNT;
        else s->used++;
        KeQuerySystemTimePrecise(&f->time);
        f->sequence=++s->seq; f->incoming=a->incoming;
        f->original=length; f->count=n;
        RtlCopyMemory(f->bytes,p,n);
        RtlZeroMemory(f->bytes+n,LIMIT-n);
    }
    KeReleaseSpinLock(&s->lock,k);
}
void Done(WDFREQUEST r,WDFIOTARGET target,PWDF_REQUEST_COMPLETION_PARAMS c,WDFCONTEXT ctx){
    SAMPLE *a=Sample(r);
    UNREFERENCED_PARAMETER(target);
    if(NT_SUCCESS(c->IoStatus.Status)){
#ifdef USB_TAP
        if(USBD_SUCCESS(a->urb->UrbHeader.Status))
            Record((STREAM*)ctx,a,a->urb->UrbBulkOrInterruptTransfer.TransferBufferLength);
#else
        Record((STREAM*)ctx,a,(ULONG)c->IoStatus.Information);
#endif
    }
    WdfRequestCompleteWithInformation(r,c->IoStatus.Status,c->IoStatus.Information);
}
static void Forward(WDFQUEUE q,WDFREQUEST r,BOOLEAN watch){
    WDFDEVICE d=WdfIoQueueGetDevice(q);
    WDFDEVICE ctrl=Filter(d)->control;
    WDF_REQUEST_SEND_OPTIONS opt;
    WDF_REQUEST_SEND_OPTIONS_INIT(&opt,WDF_REQUEST_SEND_OPTION_SEND_AND_FORGET);
    if(watch && ctrl && Stream(ctrl)->active){
        WdfRequestFormatRequestUsingCurrentType(r);
        WdfRequestSetCompletionRoutine(r,Done,Stream(ctrl));
        if(WdfRequestSend(r,WdfDeviceGetIoTarget(d),NULL)) return;
    }else if(WdfRequestSend(r,WdfDeviceGetIoTarget(d),&opt)) return;
    WdfRequestComplete(r,WdfRequestGetStatus(r));
}
#ifdef USB_TAP
void Usb(WDFQUEUE q,WDFREQUEST r,size_t out,size_t in,ULONG code){
    BOOLEAN watch=FALSE;
    UNREFERENCED_PARAMETER(out); UNREFERENCED_PARAMETER(in);
    if(code==IOCTL_INTERNAL_USB_SUBMIT_URB && WdfRequestGetRequestorMode(r)==KernelMode){
        PIRP irp=WdfRequestWdmGetIrp(r);
        PURB u=IoGetCurrentIrpStackLocation(irp)->Parameters.Others.Argument1;
        if(u && u->UrbHeader.Function==URB_FUNCTION_BULK_OR_INTERRUPT_TRANSFER &&
           u->UrbHeader.Length>=sizeof(struct _URB_BULK_OR_INTERRUPT_TRANSFER)){
            struct _URB_BULK_OR_INTERRUPT_TRANSFER *t=&u->UrbBulkOrInterruptTransfer;
            SAMPLE *a=Sample(r);
            a->urb=u; a->buffer=t->TransferBuffer; a->mdl=t->TransferBufferMDL;
            a->limit=t->TransferBufferLength;
            a->incoming=(BOOLEAN)!!(t->TransferFlags&USBD_TRANSFER_DIRECTION_IN);
            watch=TRUE;
        }
    }
    Forward(q,r,watch);
}
#else
static void Serial(WDFQUEUE q,WDFREQUEST r,size_t len,BOOLEAN incoming){
    SAMPLE *a=Sample(r); size_t size=0;
    NTSTATUS st=incoming?WdfRequestRetrieveOutputBuffer(r,1,&a->buffer,&size):
                         WdfRequestRetrieveInputBuffer(r,1,&a->buffer,&size);
    a->mdl=NULL; a->limit=(ULONG)min(size,len); a->incoming=incoming;
    Forward(q,r,NT_SUCCESS(st));
}
void Read(WDFQUEUE q,WDFREQUEST r,size_t len){Serial(q,r,len,TRUE);}
void Write(WDFQUEUE q,WDFREQUEST r,size_t len){Serial(q,r,len,FALSE);}
#endif
void Release(WDFOBJECT obj){
    WDFDEVICE ctrl=Filter(obj)->control;
    if(ctrl) WdfObjectDelete(ctrl);
}
/* Channel identity is read-only metadata. No COM handle is opened.
   Encode the instance ID one UTF-16 code unit at a time so two composite
   interfaces never collapse to the same name after separator replacement. */
static void ChannelIdentity(WDFDEVICE d, WCHAR *name, size_t capacity, LONG id) {
    static const DEVPROPKEY instance = {
        {0x78c34fc8,0x104a,0x4aca,{0x9e,0xa4,0x52,0x4d,0x52,0x99,0x6e,0x57}},256
    };
    static const WCHAR digits[]=L"0123456789ABCDEF";
    PDEVICE_OBJECT pdo=WdfDeviceWdmGetPhysicalDevice(d);
    WCHAR value[256],encoded[1025],port[32]={0};
    ULONG used=0;
    DEVPROPTYPE type=0;
    RtlStringCchPrintfW(name,capacity,L"\\Device\\" TAP L"%ld",id);
    if(!pdo) return;
    if(NT_SUCCESS(IoGetDevicePropertyData(pdo,&instance,LOCALE_NEUTRAL,0,
            sizeof(value),value,&used,&type)) && type==DEVPROP_TYPE_STRING &&
            used>=4 && used<=sizeof(value) && !(used&1) && !value[used/2-1]){
        ULONG j=0;
        for(ULONG i=0;i<used/2-1;i++){
            const WCHAR v=value[i];
            encoded[j++]=digits[v>>12];encoded[j++]=digits[(v>>8)&15];
            encoded[j++]=digits[(v>>4)&15];encoded[j++]=digits[v&15];
        }
        encoded[j]=0;
        RtlStringCchPrintfW(name,capacity,L"\\Device\\" TAP L"%ld@ID.%ws",id,encoded);
        return;
    }
#ifndef USB_TAP
    {
        WDFKEY key;
        DECLARE_CONST_UNICODE_STRING(label,L"PortName");
        if(NT_SUCCESS(WdfDeviceOpenRegistryKey(d,PLUGPLAY_REGKEY_DEVICE,KEY_QUERY_VALUE,
                    WDF_NO_OBJECT_ATTRIBUTES,&key))){
            NTSTATUS rc=WdfRegistryQueryValue(key,&label,sizeof(port),port,&used,&type);
            WdfRegistryClose(key);
            if(NT_SUCCESS(rc) && type==REG_SZ && used>=10 && used<=sizeof(port) &&
               !(used&1) && !port[used/2-1] && port[0]=='C' && port[1]=='O' && port[2]=='M'){
                ULONG i=3;
                while(i<used/2-1 && port[i]>='0' && port[i]<='9') i++;
                if(i==used/2-1){
                    RtlStringCchPrintfW(name,capacity,L"\\Device\\" TAP L"%ld@PORT.%ws",id,port);
                    return;
                }
            }
        }
    }
#else
    UNREFERENCED_PARAMETER(port);
#endif
    if(NT_SUCCESS(IoGetDeviceProperty(pdo,DevicePropertyPhysicalDeviceObjectName,
            sizeof(value),value,&used)) && used>=4 && used<=sizeof(value) && !(used&1)){
        value[used/2-1]=0;
        for(ULONG j=0;j<used/2;j++) if(value[j]==L'\\') value[j]=L'_';
        RtlStringCchPrintfW(name,capacity,L"\\Device\\" TAP L"%ld@%ws",id,value);
    }
}
static NTSTATUS Channel(WDFDRIVER driver,WDFDEVICE d){
    DECLARE_CONST_UNICODE_STRING(acl,L"D:P(A;;GA;;;SY)(A;;GA;;;BA)");
    PWDFDEVICE_INIT init=WdfControlDeviceInitAllocate(driver,&acl);
    WCHAR name[1100]; UNICODE_STRING str;
    WDF_FILEOBJECT_CONFIG files; WDF_OBJECT_ATTRIBUTES attr;
    WDF_IO_QUEUE_CONFIG config; WDFDEVICE ctrl;
    LONG id=InterlockedIncrement(&serial);
    NTSTATUS st;
    if(!init) return STATUS_INSUFFICIENT_RESOURCES;
    ChannelIdentity(d,name,RTL_NUMBER_OF(name),id);
    RtlInitUnicodeString(&str,name);
    st=WdfDeviceInitAssignName(init,&str);
    if(!NT_SUCCESS(st)) goto fail;
    WdfDeviceInitSetExclusive(init,TRUE);
    WdfDeviceInitSetIoType(init,WdfDeviceIoBuffered);
    WDF_FILEOBJECT_CONFIG_INIT(&files,Open,NULL,Close);
    WdfDeviceInitSetFileObjectConfig(init,&files,WDF_NO_OBJECT_ATTRIBUTES);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attr,STREAM);
    st=WdfDeviceCreate(&init,&attr,&ctrl);
    if(!NT_SUCCESS(st)) goto fail;
    KeInitializeSpinLock(&Stream(ctrl)->lock);
    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&config,WdfIoQueueDispatchSequential);
    config.EvtIoRead=Poll;
    st=WdfIoQueueCreate(ctrl,&config,WDF_NO_OBJECT_ATTRIBUTES,NULL);
    if(!NT_SUCCESS(st)) goto discard;
    RtlStringCchPrintfW(name,80,L"\\DosDevices\\Global\\" TAP L"%ld",id);
    RtlInitUnicodeString(&str,name);
    st=WdfDeviceCreateSymbolicLink(ctrl,&str);
    if(!NT_SUCCESS(st)) goto discard;
    Filter(d)->control=ctrl;
    WdfControlFinishInitializing(ctrl);
    return STATUS_SUCCESS;
discard:
    WdfObjectDelete(ctrl);
fail:
    if(init) WdfDeviceInitFree(init);
    return st;
}
NTSTATUS Add(WDFDRIVER driver,PWDFDEVICE_INIT init){
    WDF_OBJECT_ATTRIBUTES attr; WDFDEVICE d;
    WDF_IO_QUEUE_CONFIG config; NTSTATUS st;
    WdfFdoInitSetFilter(init);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attr,SAMPLE);
    WdfDeviceInitSetRequestAttributes(init,&attr);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attr,FILTER);
    attr.EvtCleanupCallback=Release;
    st=WdfDeviceCreate(&init,&attr,&d);
    if(!NT_SUCCESS(st)) return st;
    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&config,WdfIoQueueDispatchParallel);
    config.PowerManaged=WdfFalse;
#ifdef USB_TAP
    config.EvtIoInternalDeviceControl=Usb;
#else
    config.EvtIoRead=Read; config.EvtIoWrite=Write;
#endif
    st=WdfIoQueueCreate(d,&config,WDF_NO_OBJECT_ATTRIBUTES,NULL);
    if(NT_SUCCESS(st)) (void)Channel(driver,d);
    return STATUS_SUCCESS;
}
NTSTATUS DriverEntry(PDRIVER_OBJECT obj,PUNICODE_STRING path){
    WDF_DRIVER_CONFIG config;
    WDF_DRIVER_CONFIG_INIT(&config,Add);
    return WdfDriverCreate(obj,path,WDF_NO_OBJECT_ATTRIBUTES,&config,WDF_NO_HANDLE);
}
