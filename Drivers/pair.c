#include <ntddk.h>
#include <wdf.h>
#include <ntddser.h>
#include <ntstrsafe.h>
#define CAP 65536
typedef struct {
    KSPIN_LOCK lock;
    ULONG head,used,events;
    UCHAR data[CAP];
} FIFO;
#define MAX_PAIRS 16
#define NPORTS (MAX_PAIRS*2)
#define RECORDS 64
#define PAYLOAD 4096
#define PAIR_IOCTL CTL_CODE(FILE_DEVICE_UNKNOWN,0x801,METHOD_BUFFERED,FILE_WRITE_ACCESS)
typedef struct { LARGE_INTEGER time; ULONG seq,original,count,incoming; UCHAR bytes[PAYLOAD]; } FRAME;
C_ASSERT(sizeof(FRAME)==4120);
typedef struct { KSPIN_LOCK lock; ULONG head,used,seq; FRAME *frames; } MONITOR;
typedef struct { ULONG slot,number; BOOLEAN tap; } ENDPOINT;
typedef struct { BOOLEAN opened; } FILESTATE;
typedef struct { ULONG op,slot,a,b; } COMMAND;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(ENDPOINT,Endpoint)
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(FILESTATE,FileState)
static FIFO lines[NPORTS];
static MONITOR monitors[NPORTS];
static WDFDEVICE ports[NPORTS],taps[NPORTS],manager;
static WDFKEY settings;
static ULONG pairs[MAX_PAIRS];
static volatile LONG users[MAX_PAIRS];
EVT_WDF_DEVICE_FILE_CREATE OpenEndpoint;
EVT_WDF_FILE_CLOSE CloseEndpoint;
EVT_WDF_IO_QUEUE_IO_READ Poll;
EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL Manage;
static BOOLEAN Claim(ULONG slot){
    LONG n;
    do{
        n=InterlockedCompareExchange(&users[slot],0,0);
        if(n<0 || n>=4) return FALSE;
    }while(InterlockedCompareExchange(&users[slot],n+1,n)!=n);
    return TRUE;
}
void OpenEndpoint(WDFDEVICE d,WDFREQUEST r,WDFFILEOBJECT f){
    ENDPOINT *e=Endpoint(d);
    if(!Claim(e->slot)){WdfRequestComplete(r,STATUS_DEVICE_BUSY);return;}
    if(e->tap){
        MONITOR *m=&monitors[e->number]; KIRQL k;
        FRAME *frames=ExAllocatePool2(POOL_FLAG_NON_PAGED,sizeof(FRAME)*RECORDS,'pDrT');
        if(!frames){InterlockedDecrement(&users[e->slot]);WdfRequestComplete(r,STATUS_INSUFFICIENT_RESOURCES);return;}
        KeAcquireSpinLock(&m->lock,&k);
        m->used=m->head=m->seq=0;m->frames=frames;
        KeReleaseSpinLock(&m->lock,k);
    }
    FileState(f)->opened=TRUE;
    WdfRequestComplete(r,STATUS_SUCCESS);
}
void CloseEndpoint(WDFFILEOBJECT f){
    ENDPOINT *e=Endpoint(WdfFileObjectGetDevice(f));
    if(!FileState(f)->opened)return;
    if(e->tap){
        MONITOR *m=&monitors[e->number];FRAME *frames;KIRQL k;
        KeAcquireSpinLock(&m->lock,&k);frames=m->frames;m->frames=NULL;m->used=0;
        KeReleaseSpinLock(&m->lock,k);
        if(frames)ExFreePoolWithTag(frames,'pDrT');
    }
    InterlockedDecrement(&users[e->slot]);
}
static void Configure(PWDFDEVICE_INIT init){
    WDF_FILEOBJECT_CONFIG config;WDF_OBJECT_ATTRIBUTES a;
    WDF_FILEOBJECT_CONFIG_INIT(&config,OpenEndpoint,CloseEndpoint,NULL);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&a,FILESTATE);
    a.SynchronizationScope=WdfSynchronizationScopeNone;
    WdfDeviceInitSetFileObjectConfig(init,&config,&a);
}
static NTSTATUS Bind(WDFDEVICE d,ULONG index,BOOLEAN tap){
    WDF_OBJECT_ATTRIBUTES a;ENDPOINT *e;
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&a,ENDPOINT);
    NTSTATUS st=WdfObjectAllocateContext(d,&a,(PVOID*)&e);
    if(NT_SUCCESS(st)){e->slot=index/2;e->number=index;e->tap=tap;}
    return st;
}
static void Mirror(ULONG index,ULONG rx,PUCHAR buf,ULONG len,LARGE_INTEGER time){
    MONITOR *m=&monitors[index];KIRQL k;
    while(len){
        ULONG n=min(PAYLOAD,len);
        KeAcquireSpinLock(&m->lock,&k);
        if(!m->frames){KeReleaseSpinLock(&m->lock,k);return;}
        FRAME *f=&m->frames[(m->head+m->used)%RECORDS];
        if(m->used==RECORDS)m->head=(m->head+1)%RECORDS;else m->used++;
        f->seq=++m->seq;f->time=time;f->original=f->count=n;f->incoming=rx;
        RtlCopyMemory(f->bytes,buf,n);
        RtlZeroMemory(f->bytes+n,PAYLOAD-n);
        KeReleaseSpinLock(&m->lock,k);
        len-=n;buf+=n;
    }
}
void Poll(WDFQUEUE q,WDFREQUEST r,size_t length){
    MONITOR *m=&monitors[Endpoint(WdfIoQueueGetDevice(q))->number];FRAME *out;KIRQL k;size_t n=0;
    NTSTATUS st=WdfRequestRetrieveOutputBuffer(r,sizeof(FRAME),(PVOID*)&out,NULL);
    if(NT_SUCCESS(st)){
        while(n<min(length/sizeof(FRAME),32)){
            KeAcquireSpinLock(&m->lock,&k);
            if(!m->frames||!m->used){KeReleaseSpinLock(&m->lock,k);break;}
            RtlCopyMemory(out+n,&m->frames[m->head],sizeof(FRAME));
            m->head=(m->head+1)%RECORDS;m->used--;
            KeReleaseSpinLock(&m->lock,k);n++;
        }
    }
    WdfRequestCompleteWithInformation(r,st,n*sizeof(FRAME));
}

typedef struct {
    FIFO *rx,*tx;
    SERIAL_TIMEOUTS timeout;
    SERIAL_BAUD_RATE rate;
    SERIAL_LINE_CONTROL line;
    SERIAL_CHARS chars;
    SERIAL_HANDFLOW flow;
    ULONG mask;
    WDFQUEUE reads,waits;
    WDFTIMER timer;
    WCHAR name[44];
    BOOLEAN registered;
} PORT;
typedef struct { ULONGLONG until; } DEADLINE;
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(PORT,Port)
WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(DEADLINE,Deadline)

DRIVER_INITIALIZE DriverEntry;
EVT_WDF_DRIVER_UNLOAD Unload;
EVT_WDF_IO_QUEUE_IO_READ ReadPort;
EVT_WDF_IO_QUEUE_IO_WRITE WritePort;
EVT_WDF_IO_QUEUE_IO_DEVICE_CONTROL Control;
EVT_WDF_TIMER Tick;
static ULONG Available(FIFO *f){
    KIRQL k; ULONG n;
    KeAcquireSpinLock(&f->lock,&k); n=f->used; KeReleaseSpinLock(&f->lock,k);
    return n;
}
static void Transfer(WDFREQUEST r, FIFO *f,BOOLEAN write){
    KIRQL k; PUCHAR buf; size_t len; ULONG n,pos,first;
    NTSTATUS st=write?WdfRequestRetrieveInputBuffer(r,1,(PVOID*)&buf,&len):
                      WdfRequestRetrieveOutputBuffer(r,1,(PVOID*)&buf,&len);
    if(!NT_SUCCESS(st)){WdfRequestComplete(r,st);return;}
    KeAcquireSpinLock(&f->lock,&k);
    n=(ULONG)min(len,write?CAP-f->used:f->used);
    pos=write?(f->head+f->used)%CAP:f->head;
    first=min(n,CAP-pos);
    if(write){
        RtlCopyMemory(f->data+pos,buf,first);
        RtlCopyMemory(f->data,buf+first,n-first);
        f->used+=n;
        if(n) f->events|=SERIAL_EV_RXCHAR;
    }else{
        RtlCopyMemory(buf,f->data+pos,first);
        RtlCopyMemory(buf+first,f->data,n-first);
        f->used-=n; f->head=(pos+n)%CAP;
    }
    KeReleaseSpinLock(&f->lock,k);
    if(write && n){
        LARGE_INTEGER time;ULONG dest=(ULONG)(f-lines);
        KeQuerySystemTimePrecise(&time);
        Mirror(dest^1,0,buf,n,time);Mirror(dest,1,buf,n,time);
    }
    WdfRequestCompleteWithInformation(r,write&&!n?STATUS_DEVICE_BUSY:STATUS_SUCCESS,n);
}
void WritePort(WDFQUEUE q,WDFREQUEST r,size_t length){
    UNREFERENCED_PARAMETER(length);
    Transfer(r,Port(WdfIoQueueGetDevice(q))->tx,TRUE);
}
static void Pend(WDFREQUEST r,WDFQUEUE q){
    NTSTATUS st=WdfRequestForwardToIoQueue(r,q);
    if(!NT_SUCCESS(st)) WdfRequestComplete(r,st);
}
void ReadPort(WDFQUEUE q,WDFREQUEST r,size_t length){
    PORT *p=Port(WdfIoQueueGetDevice(q));
    SERIAL_TIMEOUTS *t=&p->timeout;
    ULONGLONG ms=t->ReadTotalTimeoutConstant;
    if(t->ReadTotalTimeoutMultiplier!=MAXULONG)
        ms+=length*t->ReadTotalTimeoutMultiplier;
    if(Available(p->rx) || (!ms && t->ReadIntervalTimeout==MAXULONG)){
        Transfer(r,p->rx,FALSE);return;
    }
    Deadline(r)->until=ms?KeQueryInterruptTime()+min(ms,MAXULONG)*10000ULL:MAXULONGLONG;
    Pend(r,p->reads);
}
static void Reply(WDFREQUEST r,ULONG value){
    PULONG buf;
    NTSTATUS st=WdfRequestRetrieveOutputBuffer(r,4,(PVOID*)&buf,NULL);
    if(NT_SUCCESS(st)) *buf=value;
    WdfRequestCompleteWithInformation(r,st,NT_SUCCESS(st)?4:0);
}
void Tick(WDFTIMER timer){
    PORT *p=Port(WdfTimerGetParentObject(timer)); WDFREQUEST r;
    if(NT_SUCCESS(WdfIoQueueRetrieveNextRequest(p->reads,&r))){
        if(Available(p->rx) || Deadline(r)->until<=KeQueryInterruptTime())
            Transfer(r,p->rx,FALSE);
        else {
            NTSTATUS st=WdfRequestRequeue(r);
            if(!NT_SUCCESS(st)) WdfRequestComplete(r,st);
        }
    }
    if(p->mask && (p->rx->events&p->mask) &&
       NT_SUCCESS(WdfIoQueueRetrieveNextRequest(p->waits,&r))){
        KIRQL k; ULONG ev;
        KeAcquireSpinLock(&p->rx->lock,&k);
        ev=p->rx->events&p->mask; p->rx->events&=~ev;
        KeReleaseSpinLock(&p->rx->lock,k);
        Reply(r,ev);
    }
}
#define GET(x) do { size_t n=sizeof(x); st=WdfRequestRetrieveOutputBuffer(r,n,&buf,NULL); if(NT_SUCCESS(st)){RtlCopyMemory(buf,&(x),n); sent=n;} } while(0)
#define SET(x) do { size_t n=sizeof(x); st=WdfRequestRetrieveInputBuffer(r,n,&buf,NULL); if(NT_SUCCESS(st)) RtlCopyMemory(&(x),buf,n); } while(0)
void Control(WDFQUEUE q,WDFREQUEST r,size_t out,size_t in,ULONG code){
    PORT *p=Port(WdfIoQueueGetDevice(q)); WDFREQUEST old;
    PVOID buf; NTSTATUS st=STATUS_SUCCESS; size_t sent=0;
    UNREFERENCED_PARAMETER(out);UNREFERENCED_PARAMETER(in);
    switch(code){
    case IOCTL_SERIAL_GET_BAUD_RATE: GET(p->rate);break;
    case IOCTL_SERIAL_SET_BAUD_RATE: SET(p->rate);break;
    case IOCTL_SERIAL_GET_LINE_CONTROL: GET(p->line);break;
    case IOCTL_SERIAL_SET_LINE_CONTROL: SET(p->line);break;
    case IOCTL_SERIAL_GET_HANDFLOW: GET(p->flow);break;
    case IOCTL_SERIAL_SET_HANDFLOW: SET(p->flow);break;
    case IOCTL_SERIAL_GET_CHARS: GET(p->chars);break;
    case IOCTL_SERIAL_SET_CHARS: SET(p->chars);break;
    case IOCTL_SERIAL_GET_TIMEOUTS: GET(p->timeout);break;
    case IOCTL_SERIAL_SET_TIMEOUTS: SET(p->timeout);break;
    case IOCTL_SERIAL_GET_WAIT_MASK: GET(p->mask);break;
    case IOCTL_SERIAL_SET_WAIT_MASK:
        SET(p->mask);
        while(NT_SUCCESS(WdfIoQueueRetrieveNextRequest(p->waits,&old))) Reply(old,0);
        break;
    case IOCTL_SERIAL_WAIT_ON_MASK:
        if(!p->mask || out<4) st=STATUS_INVALID_PARAMETER;
        else {Pend(r,p->waits);return;}
        break;
    case IOCTL_SERIAL_GET_COMMSTATUS:{
        SERIAL_STATUS s;
        RtlZeroMemory(&s,sizeof(s)); s.AmountInInQueue=Available(p->rx); GET(s);break;
    }
    case IOCTL_SERIAL_GET_PROPERTIES:{
        SERIAL_COMMPROP props;
        RtlZeroMemory(&props,sizeof(props));
        props.PacketLength=sizeof(props); props.PacketVersion=2;
        props.ServiceMask=SERIAL_SP_SERIALCOMM; props.ProvSubType=SERIAL_SP_RS232;
        props.MaxBaud=SERIAL_BAUD_USER; props.SettableBaud=0x1007ffff;
        props.MaxRxQueue=props.MaxTxQueue=props.CurrentRxQueue=props.CurrentTxQueue=CAP;
        props.ProvCapabilities=SERIAL_PCF_TOTALTIMEOUTS;
        props.SettableParams=15;props.SettableData=15;props.SettableStopParity=0x1f07;
        GET(props);break;
    }
    case IOCTL_SERIAL_PURGE:{
        ULONG flags=0; SET(flags);
        if(flags&SERIAL_PURGE_RXCLEAR){
            KIRQL k;KeAcquireSpinLock(&p->rx->lock,&k);
            p->rx->used=p->rx->events=0;
            KeReleaseSpinLock(&p->rx->lock,k);
        }
        if(flags&SERIAL_PURGE_RXABORT)
            while(NT_SUCCESS(WdfIoQueueRetrieveNextRequest(p->reads,&old))) WdfRequestComplete(old,STATUS_CANCELLED);
        break;
    }
    case IOCTL_SERIAL_GET_MODEMSTATUS: Reply(r,0xb0);return;
    case IOCTL_SERIAL_GET_DTRRTS: Reply(r,3);return;
    case IOCTL_SERIAL_SET_QUEUE_SIZE: case IOCTL_SERIAL_SET_DTR: case IOCTL_SERIAL_CLR_DTR:
    case IOCTL_SERIAL_SET_RTS: case IOCTL_SERIAL_CLR_RTS: case IOCTL_SERIAL_SET_BREAK_ON:
    case IOCTL_SERIAL_SET_BREAK_OFF: case IOCTL_SERIAL_SET_XON: case IOCTL_SERIAL_SET_XOFF:
    case IOCTL_SERIAL_RESET_DEVICE: break;
    default: st=STATUS_INVALID_DEVICE_REQUEST;
    }
    WdfRequestCompleteWithInformation(r,st,sent);
}
static NTSTATUS Make(WDFDRIVER driver,ULONG index,ULONG number,ULONG peer){
    DECLARE_CONST_UNICODE_STRING(acl,L"D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
    PWDFDEVICE_INIT init=WdfControlDeviceInitAllocate(driver,&acl);
    WDF_OBJECT_ATTRIBUTES attr; WDF_IO_QUEUE_CONFIG queue; WDF_TIMER_CONFIG timer;
    WCHAR name[44],link[64],com[16]; UNICODE_STRING str;
    WDFDEVICE d; PORT *p; NTSTATUS st;
    if(!init) return STATUS_INSUFFICIENT_RESOURCES;
    RtlStringCchPrintfW(name,44,L"\\Device\\TracePairV%lu_%lu",number,peer);
    RtlStringCchPrintfW(link,64,L"\\DosDevices\\Global\\COM%lu",number);
    RtlStringCchPrintfW(com,16,L"COM%lu",number);
    RtlInitUnicodeString(&str,name);
    st=WdfDeviceInitAssignName(init,&str);
    if(!NT_SUCCESS(st)){WdfDeviceInitFree(init);return st;}
    WdfDeviceInitSetDeviceType(init,FILE_DEVICE_SERIAL_PORT);
    WdfDeviceInitSetIoType(init,WdfDeviceIoBuffered);
    WdfDeviceInitSetExclusive(init,TRUE);Configure(init);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attr,DEADLINE);
    WdfDeviceInitSetRequestAttributes(init,&attr);
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attr,PORT);
    attr.SynchronizationScope=WdfSynchronizationScopeDevice;
    st=WdfDeviceCreate(&init,&attr,&d);
    if(!NT_SUCCESS(st)){if(init) WdfDeviceInitFree(init);return st;}
    ports[index]=d;p=Port(d); RtlStringCchCopyW(p->name,44,name);
    p->rx=&lines[index];p->tx=&lines[index^1];
    st=Bind(d,index,FALSE);if(!NT_SUCCESS(st))return st;
    p->line.WordLength=8;p->rate.BaudRate=115200;
    p->chars.XonChar=17;p->chars.XoffChar=19;
    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&queue,WdfIoQueueDispatchParallel);
    queue.EvtIoRead=ReadPort; queue.EvtIoWrite=WritePort; queue.EvtIoDeviceControl=Control;
    st=WdfIoQueueCreate(d,&queue,WDF_NO_OBJECT_ATTRIBUTES,NULL);
    if(!NT_SUCCESS(st)) return st;
    WDF_IO_QUEUE_CONFIG_INIT(&queue,WdfIoQueueDispatchManual);
    st=WdfIoQueueCreate(d,&queue,WDF_NO_OBJECT_ATTRIBUTES,&p->reads);
    if(!NT_SUCCESS(st)) return st;
    st=WdfIoQueueCreate(d,&queue,WDF_NO_OBJECT_ATTRIBUTES,&p->waits);
    if(!NT_SUCCESS(st)) return st;
    WDF_TIMER_CONFIG_INIT_PERIODIC(&timer,Tick,10);
    WDF_OBJECT_ATTRIBUTES_INIT(&attr);attr.ParentObject=d;
    st=WdfTimerCreate(&timer,&attr,&p->timer);
    if(!NT_SUCCESS(st)) return st;
    RtlInitUnicodeString(&str,link);
    st=WdfDeviceCreateSymbolicLink(d,&str);
    if(!NT_SUCCESS(st)) return st;
    st=RtlWriteRegistryValue(RTL_REGISTRY_DEVICEMAP,L"SERIALCOMM",name,REG_SZ,com,(ULONG)((wcslen(com)+1)*2));
    p->registered=NT_SUCCESS(st);
    return st;
}
static NTSTATUS MakeControl(WDFDRIVER driver,ULONG index,ULONG number,BOOLEAN admin){
    DECLARE_CONST_UNICODE_STRING(acl,L"D:P(A;;GA;;;SY)(A;;GA;;;BA)");
    PWDFDEVICE_INIT init=WdfControlDeviceInitAllocate(driver,&acl);
    WDF_IO_QUEUE_CONFIG queue;WDF_OBJECT_ATTRIBUTES attr;
    WCHAR name[96],link[96];UNICODE_STRING str;WDFDEVICE d;NTSTATUS st;
    if(!init)return STATUS_INSUFFICIENT_RESOURCES;
    if(admin){
        RtlStringCchCopyW(name,96,L"\\Device\\TracePairManager");
        RtlStringCchCopyW(link,96,L"\\DosDevices\\Global\\TracePairManager");
    }else{
        RtlStringCchPrintfW(name,96,L"\\Device\\TracePairTap%lu@PORT.COM%lu",number,number);
        RtlStringCchPrintfW(link,96,L"\\DosDevices\\Global\\TracePairTap%lu",number);
        Configure(init);WdfDeviceInitSetExclusive(init,TRUE);
    }
    WdfDeviceInitSetIoType(init,WdfDeviceIoBuffered);
    RtlInitUnicodeString(&str,name);
    st=WdfDeviceInitAssignName(init,&str);
    if(!NT_SUCCESS(st)){WdfDeviceInitFree(init);return st;}
    WDF_OBJECT_ATTRIBUTES_INIT(&attr);
    attr.ExecutionLevel=WdfExecutionLevelPassive;
    st=WdfDeviceCreate(&init,&attr,&d);
    if(!NT_SUCCESS(st)){if(init)WdfDeviceInitFree(init);return st;}
    WDF_IO_QUEUE_CONFIG_INIT_DEFAULT_QUEUE(&queue,WdfIoQueueDispatchSequential);
    if(admin){manager=d;queue.EvtIoDeviceControl=Manage;}
    else{
        taps[index]=d;queue.EvtIoRead=Poll;
        st=Bind(d,index,TRUE);if(!NT_SUCCESS(st))return st;
    }
    st=WdfIoQueueCreate(d,&queue,WDF_NO_OBJECT_ATTRIBUTES,NULL);
    if(!NT_SUCCESS(st))return st;
    RtlInitUnicodeString(&str,link);
    return WdfDeviceCreateSymbolicLink(d,&str);
}
static void Destroy(ULONG slot){
    for(ULONG i=slot*2;i<slot*2+2;i++){
        if(taps[i]){WdfObjectDelete(taps[i]);taps[i]=NULL;}
        if(ports[i]){
            PORT *p=Port(ports[i]);
            if(p->timer)WdfTimerStop(p->timer,TRUE);
            if(p->registered)RtlDeleteRegistryValue(RTL_REGISTRY_DEVICEMAP,L"SERIALCOMM",p->name);
            WdfObjectDelete(ports[i]);ports[i]=NULL;
        }
    }
}
static NTSTATUS Save(ULONG slot,ULONG value){
    WCHAR buf[20];UNICODE_STRING key;
    RtlStringCchPrintfW(buf,20,L"Pair%02lu",slot);
    RtlInitUnicodeString(&key,buf);
    NTSTATUS st=WdfRegistryAssignULong(settings,&key,value);
    if(NT_SUCCESS(st))pairs[slot]=value;
    return st;
}
static NTSTATUS AddPair(WDFDRIVER driver,ULONG slot,ULONG a,ULONG b,BOOLEAN persist){
    NTSTATUS st;
    if(a==0||b==0||a>999||b>999||a==b||ports[slot*2])return STATUS_INVALID_PARAMETER;
    for(ULONG j=0;j<MAX_PAIRS;j++){
        ULONG x=pairs[j]&0xffff,y=pairs[j]>>16;
        if(j!=slot&&(x==a||x==b||y==a||y==b))return STATUS_OBJECT_NAME_COLLISION;
    }
    for(ULONG i=slot*2;i<slot*2+2;i++){
        RtlZeroMemory(&lines[i],sizeof(FIFO));KeInitializeSpinLock(&lines[i].lock);
        KeInitializeSpinLock(&monitors[i].lock);
        st=Make(driver,i,(i&1)?b:a,(i&1)?a:b);
        if(NT_SUCCESS(st))st=MakeControl(driver,i,(i&1)?b:a,FALSE);
        if(!NT_SUCCESS(st)){Destroy(slot);return st;}
    }
    if(persist){
        st=Save(slot,a|(b<<16));
        if(!NT_SUCCESS(st)){Destroy(slot);return st;}
    }
    for(ULONG i=slot*2;i<slot*2+2;i++){
        WdfTimerStart(Port(ports[i])->timer,WDF_REL_TIMEOUT_IN_MS(10));
        WdfControlFinishInitializing(ports[i]);
        WdfControlFinishInitializing(taps[i]);
    }
    InterlockedExchange(&users[slot],0);
    return STATUS_SUCCESS;
}
void Manage(WDFQUEUE q,WDFREQUEST r,size_t out,size_t in,ULONG code){
    COMMAND *c;NTSTATUS st;ULONG slot;
    UNREFERENCED_PARAMETER(out);
    if(code!=PAIR_IOCTL||in!=sizeof(COMMAND)){WdfRequestComplete(r,STATUS_INVALID_DEVICE_REQUEST);return;}
    st=WdfRequestRetrieveInputBuffer(r,sizeof(COMMAND),(PVOID*)&c,NULL);
    if(!NT_SUCCESS(st)){WdfRequestComplete(r,st);return;}
    slot=c->slot;
    if(slot>=MAX_PAIRS||!c->a||!c->b||c->a>999||c->b>999||c->a==c->b){
        WdfRequestComplete(r,STATUS_INVALID_PARAMETER);return;
    }
    WDFDRIVER driver=WdfDeviceGetDriver(WdfIoQueueGetDevice(q));
    if(c->op==1 && pairs[slot]==0)st=AddPair(driver,slot,c->a,c->b,TRUE);
    else if(pairs[slot]!=(c->a|(c->b<<16)))st=STATUS_INVALID_PARAMETER;
    else if(c->op==3)st=AddPair(driver,slot,c->a,c->b,FALSE);
    else if(c->op==2){
        if(ports[slot*2]&&InterlockedCompareExchange(&users[slot],-1,0)!=0)st=STATUS_DEVICE_BUSY;
        else{
            st=Save(slot,0);
            if(NT_SUCCESS(st))Destroy(slot);
            else if(ports[slot*2])InterlockedExchange(&users[slot],0);
        }
    }else st=STATUS_INVALID_DEVICE_REQUEST;
    WdfRequestComplete(r,st);
}
void Unload(WDFDRIVER driver){
    UNREFERENCED_PARAMETER(driver);
    if(manager){WdfObjectDelete(manager);manager=NULL;}
    for(ULONG j=0;j<MAX_PAIRS;j++)Destroy(j);
    if(settings){WdfRegistryClose(settings);settings=NULL;}
}
NTSTATUS DriverEntry(PDRIVER_OBJECT obj,PUNICODE_STRING path){
    WDF_DRIVER_CONFIG cfg;WDFDRIVER driver;NTSTATUS st;
    WDF_DRIVER_CONFIG_INIT(&cfg,WDF_NO_EVENT_CALLBACK);
    cfg.DriverInitFlags=WdfDriverInitNonPnpDriver;cfg.EvtDriverUnload=Unload;
    st=WdfDriverCreate(obj,path,WDF_NO_OBJECT_ATTRIBUTES,&cfg,&driver);
    if(!NT_SUCCESS(st))return st;
    st=WdfDriverOpenParametersRegistryKey(driver,KEY_READ|KEY_SET_VALUE,WDF_NO_OBJECT_ATTRIBUTES,&settings);
    if(!NT_SUCCESS(st))return st;
    st=MakeControl(driver,0,0,TRUE);
    if(!NT_SUCCESS(st)){Unload(driver);return st;}
    for(ULONG i=0;i<MAX_PAIRS;i++){
        WCHAR buf[20];UNICODE_STRING key;ULONG v=0;
        users[i]=-1;RtlStringCchPrintfW(buf,20,L"Pair%02lu",i);RtlInitUnicodeString(&key,buf);
        if(NT_SUCCESS(WdfRegistryQueryULong(settings,&key,&v)))pairs[i]=v;
    }
    for(ULONG i=0;i<MAX_PAIRS;i++){
        if(pairs[i])(void)AddPair(driver,i,pairs[i]&0xffff,pairs[i]>>16,FALSE);
    }
    WdfControlFinishInitializing(manager);
    return STATUS_SUCCESS;
}
